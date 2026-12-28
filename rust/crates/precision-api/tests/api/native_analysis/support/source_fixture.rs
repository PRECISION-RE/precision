use crate::support::{Harness, attested_native_parts, human};
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_claims::{Claim, NamespaceId, NativeQualification, NativeQualificationRefusal};
use precision_journal::{
    DerivedRecipe, EvidenceKind, Journal, NamespaceEvidence, PendingCause, PublicationOutcome,
    PublicationResources,
};
use precision_operations::OperationsConfig;
use precision_resource_bounds::{BoundRole, ResourceBound, ResourceRunOwner};
use precision_store::Store;

/// Valid native payloads with independently publishable qualification refusals.
#[derive(bon::Builder)]
pub(in crate::native_analysis) struct NativeSourceFixture {
    pub(in crate::native_analysis) harness: Harness,
    pub(in crate::native_analysis) namespace: NamespaceId,
    recipe: DerivedRecipe,
    claims: Vec<Claim>,
    qualification: NativeQualification,
    producer: ResourceRunOwner,
    context: precision_pass_host::PassContext,
}

impl NativeSourceFixture {
    pub(in crate::native_analysis) fn new() -> Self {
        let harness =
            Harness::with_parts(OperationsConfig::builder().build(), attested_native_parts());
        let mut code = vec![0xcc; 0x200];
        code[..11].copy_from_slice(&[0xe8, 0x1b, 0, 0, 0, 0xa1, 0x28, 0x10, 0x40, 0, 0xc3]);
        code[0x20] = 0xc3;
        let path = harness.directory.root().join("source-roles.exe");
        std::fs::write(&path, precision_fixtures::small_image_with_code(&code)).unwrap();
        let operations = harness.api.operations();
        let input = operations
            .load_input(&path, &human("source-fixture", "alice"))
            .unwrap()
            .continue_value()
            .expect("test operation completed")
            .image()
            .identity();
        operations
            .produce_native(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        let journal = operations.project().journal();
        let original = journal
            .namespace_summaries_page(None, None, usize::MAX)
            .unwrap()
            .continue_value()
            .expect("test operation completed")
            .items
            .into_iter()
            .next()
            .unwrap();
        let claims = journal
            .namespace_claims_page(original.namespace, None, None, usize::MAX)
            .unwrap()
            .continue_value()
            .expect("test operation completed")
            .items;
        let qualification = qualification_of(journal, original.namespace, original.recipe.mapping);
        assert_ne!(claims.len(), 0);
        assert_ne!(qualification.references.len(), 0);
        assert_ne!(qualification.return_reads.len(), 0);
        assert_ne!(qualification.return_queries.len(), 0);
        let mut declarations = precision_pass_host::PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let parent = ResourceRunOwner::builder()
            .bounds(journal.bounds())
            .declarations(&declarations)
            .build();
        let parent_context = precision_pass_host::PassContext::builder()
            .resources(parent.resources())
            .deadline(precision_pass_host::Deadline::starting_now(
                journal.bounds().pass_time_budget(),
            ))
            .build();
        let (producer, context) = parent_context
            .producer_scope(journal.bounds(), &declarations)
            .unwrap();
        let mut recipe = original.recipe;
        recipe.qualification = InputIdentity::of_content(b"api-source-role-fixture-v1");
        recipe.bounds = producer.resources().identity_bounds();
        let namespace = recipe.namespace().unwrap();
        let fixture = Self::builder()
            .harness(harness)
            .namespace(namespace)
            .recipe(recipe)
            .claims(claims)
            .qualification(qualification)
            .producer(producer)
            .context(context)
            .build();
        assert!(matches!(
            fixture.publish(0x20),
            PublicationOutcome::Stored { .. }
        ));
        fixture
    }

    pub(in crate::native_analysis) fn publish(&self, offset: u64) -> PublicationOutcome {
        let mut qualification = self.qualification.clone();
        qualification
            .refusals
            .push(NativeQualificationRefusal::UnprovenRoot {
                address: VirtualAddress::new(precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + offset),
            });
        self.publish_edition(&self.recipe, self.claims.clone(), qualification)
    }

    pub(in crate::native_analysis) fn pending_namespace(&self) -> NamespaceId {
        let journal = self.harness.api.operations().project().journal();
        let mut recipe = self.recipe.clone();
        recipe.qualification = InputIdentity::of_content(b"api-source-role-pending-v1");
        let namespace = recipe.namespace().unwrap();
        let capability = journal.register_native_producer(recipe).unwrap();
        journal
            .producer_pending(
                &capability,
                journal
                    .analysis_summary()
                    .unwrap()
                    .continue_value()
                    .expect("test operation completed")
                    .revision,
                PendingCause::ReconstructionRequired,
            )
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        namespace
    }

    pub(in crate::native_analysis) fn empty_namespace(&self) -> NamespaceId {
        let mut recipe = self.recipe.clone();
        recipe.qualification = InputIdentity::of_content(b"api-source-role-empty-v1");
        let namespace = recipe.namespace().unwrap();
        let qualification = NativeQualification {
            references: Vec::new(),
            return_reads: Vec::new(),
            return_queries: Vec::new(),
            mapping: recipe.mapping,
            refusals: Vec::new(),
        };
        assert!(matches!(
            self.publish_edition(&recipe, Vec::new(), qualification),
            PublicationOutcome::Stored { .. }
        ));
        namespace
    }

    fn publish_edition(
        &self,
        recipe: &DerivedRecipe,
        claims: Vec<Claim>,
        qualification: NativeQualification,
    ) -> PublicationOutcome {
        let journal = self.harness.api.operations().project().journal();
        let capability = journal.register_native_producer(recipe.clone()).unwrap();
        let snapshot = journal
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        let selectors: Vec<_> = qualification
            .return_queries()
            .iter()
            .map(|query| query.selector().clone())
            .collect();
        let std::ops::ControlFlow::Continue(reads) = snapshot
            .read_certificate(&selectors, &self.context)
            .unwrap()
        else {
            panic!("certificate construction stopped without a reported failure")
        };
        journal
            .publish_namespace_fixture(
                &capability,
                snapshot.revision(),
                claims,
                reads,
                qualification,
                &PublicationResources::builder()
                    .producer(&self.producer)
                    .build(),
            )
            .unwrap()
            .continue_value()
            .expect("test publication completed")
    }
}

/// Reconstructs qualification from the evidence rows of one published namespace.
fn qualification_of<S: Store>(
    journal: &Journal<S>,
    namespace: NamespaceId,
    mapping: InputIdentity,
) -> NativeQualification {
    let mut qualification = NativeQualification {
        references: Vec::new(),
        return_reads: Vec::new(),
        return_queries: Vec::new(),
        mapping,
        refusals: Vec::new(),
    };
    for kind in [
        EvidenceKind::Reference,
        EvidenceKind::ReturnRead,
        EvidenceKind::ReturnQuery,
        EvidenceKind::Refusal,
    ] {
        let page = journal
            .namespace_rows_page(namespace, kind, None, None, usize::MAX)
            .unwrap()
            .continue_value()
            .expect("test operation completed");
        for (_, row) in page.items {
            match row {
                NamespaceEvidence::Reference(value) => qualification.references.push(value),
                NamespaceEvidence::ReturnRead(value) => qualification.return_reads.push(value),
                NamespaceEvidence::ReturnQuery(value) => {
                    qualification.return_queries.push(value);
                }
                NamespaceEvidence::Refusal(value) => qualification.refusals.push(value),
                NamespaceEvidence::Read(_) => {
                    panic!("the requested kind does not contain read observations")
                }
            }
        }
    }
    qualification
}
