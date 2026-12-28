use super::evidence_file_mode::EvidenceFileMode;
use super::journal_instance_id::JournalInstanceId;
use crate::{CacheIdentity, CacheKey, CurrentConflictEvidence, JournalError, Sequence};
use precision_claims::{
    Claim, NamespaceId, ReadCertificate, ReadObservation, ReadSelector, Resolution, resolve,
    resolve_checked,
};
use precision_clock::Clock;
use precision_project_format::{EntityFile, ProjectManifest};
use precision_store::StoreRead;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Arbitration inputs and their journal generation from one committed store read.
pub struct ArbitrationSnapshot {
    /// Store reader of a read-only snapshot, for item reads after the catalogue is read; absent for a writer's snapshot.
    reader: Option<Box<dyn StoreRead + Send + Sync>>,
    journal: Option<JournalInstanceId>,
    manifest: ProjectManifest,
    entities: Vec<EntityFile>,
    sequence: Sequence,
    catalog: crate::DerivedCatalog,
    revision: crate::AnalysisRevision,
    bounds: precision_resource_bounds::ResourceBounds,
    clock: Arc<dyn Clock>,
    /// Claims of the current arbitration view, computed once from the catalogue at construction.
    current_claims: Vec<Claim>,
}

impl std::fmt::Debug for ArbitrationSnapshot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ArbitrationSnapshot")
            .field("manifest", &self.manifest)
            .field("entities", &self.entities)
            .field("sequence", &self.sequence)
            .field("catalog", &self.catalog)
            .field("revision", &self.revision)
            .field("clock", &self.clock)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::InputIdentity;
    use precision_resource_bounds::ResourceBounds;

    mod retained_evidence;

    fn conflict_with_production(
        mut production: crate::DerivedNamespace,
    ) -> (
        ArbitrationSnapshot,
        NamespaceId,
        Claim,
        crate::derived::NamespaceEvidenceMemo,
    ) {
        use crate::derived::{CatalogNamespace, NamespaceEvidenceMemo};
        use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};
        use precision_claims::{SelectedAnalysis, SelectedAnalysisSet};

        let bounds = ResourceBounds::default();
        let namespace = production.recipe.namespace().unwrap();
        let incarnation = production.read_revision.unwrap().incarnation;
        let claim = production.claims[0].clone();
        production.claims = vec![claim.clone()];
        let content = claim.content();
        let entity = competing_entity(&bounds, content);
        let selected = SelectedAnalysis::builder()
            .namespace(namespace)
            .request(production.recipe.request.clone())
            .selected_by(TrackedAttribution::Minimal(MinimalAttribution::new(
                ClientName::new("review-test").unwrap(),
            )))
            .build();
        let mut inputs = vec![
            content.element().input().unwrap(),
            production.recipe.request.input,
        ];
        inputs.sort_unstable();
        inputs.dedup();
        let memo = production.evidence.unwrap_or_else(|| {
            NamespaceEvidenceMemo::of(
                namespace,
                &production.reads,
                production.qualification.as_ref().unwrap(),
            )
            .unwrap()
        });
        production.evidence = Some(memo);
        let held = CatalogNamespace::from_full(namespace, production).unwrap();
        let snapshot = ArbitrationSnapshot::builder()
            .manifest(
                ProjectManifest::builder()
                    .inputs(inputs)
                    .selected_analysis(SelectedAnalysisSet::new(vec![selected]).unwrap())
                    .build(),
            )
            .entities(vec![entity])
            .sequence(Sequence::NONE)
            .catalog(
                crate::DerivedCatalog::builder()
                    .incarnation(incarnation)
                    .revision(Sequence::NONE)
                    .namespaces(BTreeMap::from([(namespace, held)]))
                    .build(),
            )
            .clock(Arc::new(precision_clock::SystemClock))
            .build()
            .unwrap();
        (snapshot, namespace, claim, memo)
    }

    #[test]
    fn review_refuses_a_memo_address_that_differs_from_its_evidence() {
        use std::ops::ControlFlow;

        let mut production = crate::derived::all_kinds_candidate();
        // The storage fixture's header names other rows. Bind these rows before changing only the address.
        production.evidence = None;
        let (mut snapshot, namespace, claim, memo) = conflict_with_production(production);
        let ControlFlow::Continue(original) = snapshot.review_conflicts().unwrap() else {
            panic!("review was interrupted");
        };
        let conflict = original
            .iter()
            .find(|review| review.conflict().claims().contains(&claim.id()))
            .unwrap();
        assert_ne!(conflict.evidence_files().len(), 0);
        let mut stored_memo = serde_json::to_value(memo).unwrap();
        stored_memo["address"] = serde_json::to_value(precision_claims::EvidenceAddress::new(
            InputIdentity::of_content(b"another evidence file"),
        ))
        .unwrap();
        snapshot
            .catalog
            .namespaces
            .get_mut(&namespace)
            .unwrap()
            .header
            .evidence = Some(serde_json::from_value(stored_memo).unwrap());

        let ControlFlow::Continue(listed) = snapshot.current_conflicts().unwrap() else {
            panic!("listing was interrupted");
        };
        let listed = listed
            .iter()
            .find(|review| review.conflict().id() == conflict.conflict().id())
            .unwrap();
        assert_eq!(
            listed.review_revision().unwrap(),
            conflict.review_revision().unwrap()
        );
        assert!(matches!(snapshot.review_conflicts(),
            Err(JournalError::Derived(crate::DerivedError::EvidenceMemoMismatch { namespace: actual })) if actual == namespace));
    }

    fn competing_entity(
        bounds: &ResourceBounds,
        content: &precision_claims::ClaimContent,
    ) -> EntityFile {
        use precision_claims::{ClaimContent, FactValue, NameRole, SymbolName};
        let competing = Claim::new(
            ClaimContent::builder()
                .bounds(bounds)
                .element(content.element())
                .value(FactValue::Name {
                    name: SymbolName::new("other_name_for_the_same_address").unwrap(),
                    role: NameRole::Primary,
                })
                .source(content.source())
                .producer(content.producer().clone())
                .attribution(content.attribution().clone())
                .evidence(content.evidence())
                .build()
                .unwrap(),
        );
        EntityFile::builder()
            .element(content.element())
            .claims([competing])
            .build()
            .unwrap()
    }

    #[test]
    fn namespace_metadata_admission_preserves_exact_scoped_outcomes() {
        let namespace = NamespaceId::new(InputIdentity::of_content(b"unverified-target"));
        for operation in [
            crate::UnverifiedOperation::HeaderValidation,
            crate::UnverifiedOperation::AttestationRow,
            crate::UnverifiedOperation::RowValidation,
        ] {
            let outcome = crate::NamespaceUnverified {
                namespace,
                operation,
                limit: 100,
                figure: crate::UnverifiedFigure::LowerBound(101),
            };
            let catalog = crate::DerivedCatalog::builder()
                .incarnation(InputIdentity::of_content(b"metadata-admission"))
                .revision(Sequence::NONE)
                .namespaces(BTreeMap::new())
                .unverified(std::collections::BTreeSet::from([outcome]))
                .build();
            let snapshot = ArbitrationSnapshot::builder()
                .manifest(ProjectManifest::builder().build())
                .entities(Vec::new())
                .sequence(Sequence::NONE)
                .catalog(catalog)
                .clock(Arc::new(precision_clock::SystemClock))
                .build()
                .unwrap();
            let admission = snapshot.require_namespace_metadata(namespace);
            if operation == crate::UnverifiedOperation::RowValidation {
                assert!(matches!(admission, Ok(())));
            } else {
                assert!(
                    matches!(admission, Err(crate::DerivedError::NamespaceUnverified { outcome: actual }) if actual == outcome)
                );
            }
            assert!(matches!(
                snapshot.require_namespace_metadata(NamespaceId::new(InputIdentity::of_content(
                    b"absent"
                ))),
                Ok(())
            ));
        }
    }

    #[test]
    fn producer_snapshot_debug_does_not_disclose_unkeyed_resource_capacities() {
        let catalog = crate::DerivedCatalog::builder()
            .incarnation(InputIdentity::of_content(
                b"snapshot-resource-debug-fixture",
            ))
            .revision(Sequence::NONE)
            .namespaces(BTreeMap::new())
            .build();
        let snapshots = [1000, 1001].map(|capacity| {
            ArbitrationSnapshot::builder()
                .manifest(ProjectManifest::builder().build())
                .entities(Vec::new())
                .sequence(Sequence::NONE)
                .catalog(catalog.clone())
                .bounds(
                    ResourceBounds::builder()
                        .pass_memory_bytes(capacity)
                        .build(),
                )
                .clock(Arc::new(precision_clock::SystemClock))
                .build()
                .unwrap()
        });
        let [first, second] = snapshots;
        assert_eq!(format!("{first:?}"), format!("{second:?}"));
        assert_eq!(format!("{first:#?}"), format!("{second:#?}"));
        assert!(format!("{first:?}").contains("catalog"));
        assert!(format!("{first:?}").contains("manifest"));
    }

    #[test]
    fn checked_observations_certificate_matches_owned_values_and_retains_the_original_account() {
        use precision_pass_host::{Deadline, PassBudget, PassContext};
        use precision_resource_bounds::{BoundRole, ResourceBound, ResourceRunOwner};
        use std::ops::ControlFlow;

        let bounds = ResourceBounds::default();
        let input = InputIdentity::of_content(b"certificate-image");
        let element = precision_claims::Element::new(
            input,
            precision_binary_model::StageAddress::FileImage(
                precision_binary_model::FileOffset::new(1),
            ),
        );
        let claim = precision_claims::Claim::new(
            precision_claims::ClaimContent::builder()
                .bounds(&bounds)
                .element(element)
                .value(precision_claims::FactValue::NoReturn {
                    behavior: precision_claims::ReturnBehavior::Returns,
                })
                .source(precision_claims::SourceClass::DebugInformation)
                .producer(
                    precision_claims::Producer::builder()
                        .name(precision_claims::ProducerName::new("certificate-test").unwrap())
                        .version(precision_claims::ProducerVersion::new("1.0.0").unwrap())
                        .build(),
                )
                .attribution(precision_attribution::TrackedAttribution::Minimal(
                    precision_attribution::MinimalAttribution::new(
                        precision_attribution::ClientName::new("certificate-test").unwrap(),
                    ),
                ))
                .evidence(precision_claims::EvidenceClass::Exact)
                .build()
                .unwrap(),
        );
        let fact = claim.content().fact();
        let entity = EntityFile::builder()
            .element(element)
            .claims([claim])
            .build()
            .unwrap();
        let catalog = crate::DerivedCatalog::builder()
            .incarnation(InputIdentity::of_content(b"certificate-view"))
            .revision(Sequence::NONE)
            .namespaces(BTreeMap::new())
            .build();
        let snapshot = ArbitrationSnapshot::builder()
            .manifest(ProjectManifest::builder().inputs(vec![input]).build())
            .entities(vec![entity])
            .sequence(Sequence::NONE)
            .catalog(catalog)
            .clock(Arc::new(precision_clock::SystemClock))
            .build()
            .unwrap();
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let clock = Arc::new(precision_clock::ManualClock::new());
        let context = PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_with(clock, bounds.pass_time_budget()))
            .build();
        let selectors = [
            ReadSelector::Policy,
            ReadSelector::Fact { fact },
            ReadSelector::Enumeration {
                input: Some(input),
                stage: None,
                kind: precision_claims::FactKind::NoReturn,
            },
            ReadSelector::Selection,
            ReadSelector::Policy,
        ];
        let expected = ReadCertificate::new(
            selectors
                .iter()
                .map(|selector| snapshot.observe(selector).unwrap())
                .collect(),
        );
        let ControlFlow::Continue(actual) =
            snapshot.read_certificate(&selectors, &context).unwrap()
        else {
            panic!("unexpected projection stop");
        };
        assert_eq!(actual.observations(), expected.observations());
        owner.validate_publication().unwrap();
        assert!(
            context
                .check_memory_overlap(bounds.limit(ResourceBound::PassMemory))
                .is_err()
        );
    }

    #[test]
    fn checked_observations_scheduling_witness_matches_the_owned_identity() {
        use precision_pass_host::{Deadline, PassBudget, PassContext};
        use precision_resource_bounds::{BoundRole, ResourceBound, ResourceRunOwner};
        use std::ops::ControlFlow;

        let bounds = ResourceBounds::default();
        let catalog = crate::DerivedCatalog::builder()
            .incarnation(InputIdentity::of_content(b"schedule-view"))
            .revision(Sequence::NONE)
            .namespaces(BTreeMap::new())
            .build();
        let snapshot = ArbitrationSnapshot::builder()
            .manifest(ProjectManifest::builder().build())
            .entities(Vec::new())
            .sequence(Sequence::NONE)
            .catalog(catalog)
            .clock(Arc::new(precision_clock::SystemClock))
            .build()
            .unwrap();
        let candidate = crate::derived::all_kinds_candidate();
        let selection = precision_claims::SelectedAnalysis::builder()
            .namespace(candidate.recipe.namespace().unwrap())
            .request(candidate.recipe.request.clone())
            .selected_by(precision_attribution::TrackedAttribution::Minimal(
                precision_attribution::MinimalAttribution::new(
                    precision_attribution::ClientName::new("schedule-test").unwrap(),
                ),
            ))
            .build();
        let selectors = [ReadSelector::Policy, ReadSelector::Selection];
        let owned = ReadCertificate::new(
            selectors
                .iter()
                .map(|selector| snapshot.observe(selector).unwrap())
                .collect(),
        );
        let revision = snapshot.revision();
        let encoded = precision_project_format::encode_identity(&(
            revision.incarnation,
            revision.view,
            &selection,
            owned,
        ))
        .unwrap();
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let run = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(run.resources())
            .deadline(Deadline::starting_with(
                Arc::new(precision_clock::ManualClock::new()),
                bounds.pass_time_budget(),
            ))
            .build();
        let ControlFlow::Continue(actual) = snapshot
            .scheduling_witness(&selection, &selectors, &context)
            .unwrap()
        else {
            panic!("unexpected projection stop");
        };
        assert_eq!(actual, InputIdentity::of_content(&encoded));
        run.validate_publication().unwrap();
    }
}

/// Examined analysis of one conflict with the evidence files it names.
type ExaminedEvidence = (
    precision_claims::ExaminedAnalysis,
    Vec<precision_project_format::StoredEvidence>,
);

#[bon::bon]
impl ArbitrationSnapshot {
    /// Coherent canonical and derived view; revision is computed from these exact inputs.
    ///
    /// # Errors
    /// Original selected-view identity encoding failure.
    #[builder(finish_fn = build)]
    pub fn new(
        manifest: ProjectManifest,
        entities: Vec<EntityFile>,
        sequence: Sequence,
        catalog: crate::DerivedCatalog,
        #[builder(default)] bounds: precision_resource_bounds::ResourceBounds,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, crate::DerivedError> {
        let revision = super::snapshot_read::revision_of(&manifest, &catalog, sequence, &bounds)?;
        Self::with_revision(
            manifest, entities, sequence, catalog, bounds, clock, revision,
        )
    }
}

impl ArbitrationSnapshot {
    /// Store-backed inputs consume the identity of their exact admitted census.
    ///
    /// # Errors
    /// Original current-claim resolution or admission refusal.
    pub(crate) fn from_catalog_read(
        manifest: ProjectManifest,
        entities: Vec<EntityFile>,
        sequence: Sequence,
        read: crate::derived::CatalogRead,
        bounds: precision_resource_bounds::ResourceBounds,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, crate::DerivedError> {
        let revision = read.revision(sequence);
        Self::with_revision(
            manifest,
            entities,
            sequence,
            read.catalog,
            bounds,
            clock,
            revision,
        )
    }

    fn with_revision(
        manifest: ProjectManifest,
        entities: Vec<EntityFile>,
        sequence: Sequence,
        catalog: crate::DerivedCatalog,
        bounds: precision_resource_bounds::ResourceBounds,
        clock: Arc<dyn Clock>,
        revision: crate::AnalysisRevision,
    ) -> Result<Self, crate::DerivedError> {
        let current_claims =
            crate::derived::current_claims(&manifest, &entities, &catalog, &bounds)?;
        Ok(Self {
            reader: None,
            journal: None,
            manifest,
            entities,
            sequence,
            catalog,
            revision,
            bounds,
            clock,
            current_claims,
        })
    }
}

impl ArbitrationSnapshot {
    /// Stable provider-before-consumer order over all selected scopes.
    /// A nested source stop returns `ControlFlow::Break` before an order is returned.
    ///
    /// # Errors
    /// Component ordering or configured graph admission refusal.
    pub fn analysis_order(
        &self,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<std::ops::ControlFlow<(), Vec<NamespaceId>>, crate::JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        crate::derived::dependency_order(
            &self.manifest,
            &self.catalog,
            self.reader
                .as_deref()
                .map(|reader| reader as &dyn StoreRead),
            &self.bounds,
            budget,
        )
    }

    /// Keeps the store reader of the transaction this snapshot was read from, for later item reads.
    pub(crate) fn hold_reader(&mut self, reader: Box<dyn StoreRead + Send + Sync>) {
        self.reader = Some(reader);
    }

    pub(super) fn with_journal(mut self, journal: JournalInstanceId) -> Self {
        self.journal = Some(journal);
        self
    }

    pub(super) fn belongs_to(&self, journal: JournalInstanceId) -> bool {
        self.journal == Some(journal)
    }

    pub(super) fn scoped_resolution<'claims, 'memory, 'resources, E>(
        &'claims self,
        memory: &'memory precision_resource_bounds::ScopedMemory<
            'resources,
            precision_pass_host::PassContext,
        >,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<
        precision_claims::ScopedResolvedFacts<
            'claims,
            'memory,
            'resources,
            precision_pass_host::PassContext,
        >,
        precision_claims::ResolutionAdmissionError<E>,
    >
    where
        E: std::error::Error + From<precision_resource_bounds::ResourceRunError> + 'static,
    {
        precision_claims::ScopedResolvedFacts::collect(
            &self.current_claims,
            self.manifest.policy(),
            self.manifest.inputs(),
            memory,
            checkpoint,
        )
    }

    /// Actual canonical, incarnation, derived and selected-view identity.
    #[must_use]
    pub const fn revision(&self) -> crate::AnalysisRevision {
        self.revision
    }

    /// Rejects a namespace with unverified metadata in this snapshot.
    ///
    /// # Errors
    /// The original route-keyed metadata outcome, including its operation and labelled resource figure.
    pub fn require_namespace_metadata(
        &self,
        namespace: NamespaceId,
    ) -> Result<(), crate::DerivedError> {
        self.catalog.require_metadata_verified(namespace)
    }

    /// The per-namespace bound the retained namespace exceeds under the bounds this snapshot was read with, `None` when
    /// they admit it or the snapshot holds no header for it.
    ///
    /// Read from the header alone, so the answer does not depend on the cause the namespace is pending for.
    #[must_use]
    pub fn retention_hold(&self, namespace: NamespaceId) -> Option<crate::RetentionHold> {
        let held = self.catalog.namespaces.get(&namespace)?;
        crate::derived::hold_of(held.header(), &self.bounds)
    }

    /// State of one retained namespace, `None` when the snapshot holds no header for it.
    #[must_use]
    pub fn namespace_state(&self, namespace: NamespaceId) -> Option<&crate::NamespaceState> {
        self.catalog.state(namespace)
    }

    /// The complete retained catalogue of this snapshot, for the tests of other crates; no production path reads it.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub const fn complete_catalog_for_tests(&self) -> &crate::DerivedCatalog {
        &self.catalog
    }

    /// Every semantic assertion's complete namespace ownership.
    ///
    /// A snapshot holding a store reader answers from the owner rows, so no claim row is read for it.
    /// A nested source stop returns `ControlFlow::Break` without an ownership map.
    ///
    /// # Errors
    /// [`JournalError::Derived`] for an owner row the store cannot decode.
    pub fn claim_owners(
        &self,
    ) -> Result<
        std::ops::ControlFlow<
            (),
            BTreeMap<precision_claims::ClaimId, std::collections::BTreeSet<NamespaceId>>,
        >,
        JournalError,
    > {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        if let Some(reader) = self.reader.as_deref() {
            crate::derived::read_owners(
                reader,
                &crate::derived::ActiveFamilies::read(reader)?,
                &self.bounds,
            )
        } else {
            for namespace in self.catalog.namespaces.keys() {
                self.catalog.claims(*namespace)?;
            }
            Ok(std::ops::ControlFlow::Continue(crate::derived::owners(
                &self.catalog,
            )))
        }
    }

    /// Canonical non-reproducible and selected qualified current assertions.
    #[must_use]
    pub fn current_claims(&self) -> Vec<Claim> {
        self.current_claims.clone()
    }

    /// The claims [`Self::current_claims`] returns, borrowed.
    #[must_use]
    pub fn borrowed_current_claims(&self) -> &[Claim] {
        &self.current_claims
    }

    /// Complete effective outcome for one actual read selector.
    ///
    /// # Errors
    /// Original semantic witness encoding refusal.
    pub fn observe(&self, selector: &ReadSelector) -> Result<ReadObservation, crate::DerivedError> {
        crate::derived::observe(selector, &self.manifest, &self.resolution(), &self.catalog)
    }

    /// Builds observations under the original cumulative account and deadline.
    ///
    /// A stopped enclosing wire projection returns a neutral break.
    ///
    /// # Errors
    /// Original admission, checkpoint, allocation or canonical emission refusal.
    pub fn read_certificate(
        &self,
        selectors: &[ReadSelector],
        context: &precision_pass_host::PassContext,
    ) -> Result<std::ops::ControlFlow<(), crate::AdmittedReadCertificate>, JournalError> {
        let memory = precision_resource_bounds::ScopedMemory::new(context);
        self.read_certificate_using(selectors, &memory, None)
    }

    pub(super) fn read_certificate_using(
        &self,
        selectors: &[ReadSelector],
        memory: &precision_resource_bounds::ScopedMemory<'_, precision_pass_host::PassContext>,
        facts: Option<
            &precision_claims::ScopedResolvedFacts<'_, '_, '_, precision_pass_host::PassContext>,
        >,
    ) -> Result<std::ops::ControlFlow<(), crate::AdmittedReadCertificate>, JournalError> {
        use precision_resource_bounds::{ResourceBound, ScopedMemory};
        use std::ops::ControlFlow;

        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let context = memory.admission();
        let frame_bytes = size_of::<ScopedMemory<'_, precision_pass_host::PassContext>>()
            + size_of::<Vec<ReadObservation>>()
            + size_of::<precision_pass_host::PassBudget<'_>>()
            + size_of::<ReadCertificate>()
            + size_of::<
                precision_resource_bounds::MemoryReservation<
                    '_,
                    '_,
                    precision_pass_host::PassContext,
                >,
            >()
            + size_of::<[usize; 2]>();
        let _frame = memory
            .reserve(frame_bytes as u64)
            .map_err(crate::DerivedError::from)?;
        let mut checkpoint = || {
            context
                .checkpoint()
                .map_err(crate::DerivedError::from)
                .map_err(JournalError::from)
        };
        checkpoint()?;
        context
            .resources()
            .check(ResourceBound::EntryCount, selectors.len() as u64)
            .map_err(crate::DerivedError::from)?;
        let resolved;
        let facts = if let Some(facts) = facts {
            facts
        } else {
            resolved =
                self.scoped_resolution(memory, &mut checkpoint)
                    .map_err(|error| match error {
                        precision_claims::ResolutionAdmissionError::Stopped(cause) => cause,
                        other => JournalError::ScopedResolution(Box::new(other)),
                    })?;
            &resolved
        };
        let mut count: usize = 0;
        for index in 0..selectors.len() {
            if super::read_selector_first::is_first(selectors, index, memory, &mut checkpoint)? {
                count = count
                    .checked_add(1)
                    .ok_or_else(|| {
                        context.resources().resource_refusal(
                            precision_resource_bounds::ResourceBoundError::AccountingOverflow {
                                bound: ResourceBound::EntryCount,
                                current: count as u64,
                                additional: 1,
                            },
                        )
                    })
                    .map_err(crate::DerivedError::from)?;
            }
        }
        let mut budget = precision_pass_host::PassBudget::new(context);
        budget
            .charge_storage::<crate::AdmittedReadCertificate>(0)
            .map_err(crate::DerivedError::from)?;
        for _ in 0..count {
            budget
                .charge::<ReadObservation>(0)
                .map_err(crate::DerivedError::from)?;
        }
        let mut observations = Vec::new();
        observations
            .try_reserve_exact(count)
            .map_err(JournalError::ReadCertificateAllocation)?;
        for (index, selector) in selectors.iter().enumerate() {
            if !super::read_selector_first::is_first(selectors, index, memory, &mut checkpoint)? {
                continue;
            }
            let observation_frame = memory
                .reserve(size_of::<ReadObservation>() as u64)
                .map_err(crate::DerivedError::from)?;
            let observation = match crate::derived::observe_checked(
                selector,
                &self.manifest,
                facts,
                &self.catalog,
                memory,
            )? {
                ControlFlow::Continue(observation) => observation,
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
            };
            observations.push(observation);
            drop(observation_frame);
        }
        let certificate = ReadCertificate::new_with_checkpoint(observations, &mut checkpoint)?;
        checkpoint()?;
        Ok(ControlFlow::Continue(crate::AdmittedReadCertificate::new(
            certificate,
            context.clone(),
        )))
    }

    /// Hashes the exact scheduling witness under the original certificate account.
    ///
    /// # Errors
    /// Original certificate, admission, checkpoint or canonical emission refusal.
    pub fn scheduling_witness(
        &self,
        selection: &precision_claims::SelectedAnalysis,
        selectors: &[ReadSelector],
        context: &precision_pass_host::PassContext,
    ) -> Result<std::ops::ControlFlow<(), precision_binary_model::InputIdentity>, JournalError>
    {
        use std::ops::ControlFlow;
        let certificate = match self.read_certificate(selectors, context)? {
            ControlFlow::Continue(certificate) => certificate,
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        };
        let memory = precision_resource_bounds::ScopedMemory::new(context);
        let revision = self.revision();
        let frame = memory
            .reserve(size_of::<(
                precision_binary_model::InputIdentity,
                precision_binary_model::InputIdentity,
                &precision_claims::SelectedAnalysis,
                &crate::AdmittedReadCertificate,
            )>() as u64)
            .map_err(crate::DerivedError::from)?;
        let witness = (revision.incarnation, revision.view, selection, &certificate);
        let mut checkpoint = || {
            context
                .checkpoint()
                .map_err(crate::DerivedError::from)
                .map_err(JournalError::from)
        };
        let digest = crate::derived::hash_value_checked(&witness, &memory, &mut checkpoint)?;
        drop(frame);
        Ok(digest)
    }

    /// Every original canonical and derived assertion, including excluded scopes.
    /// A nested source stop returns `ControlFlow::Break` without assertions.
    ///
    /// # Errors
    /// The refusals of reading the claim rows of a namespace the view left in the store.
    pub fn retained_claims(&self) -> Result<std::ops::ControlFlow<(), Vec<Claim>>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let mut claims: Vec<_> = self
            .entities
            .iter()
            .flat_map(|file| file.claims().iter().cloned())
            .collect();
        let mut retained = 0;
        for namespace in self.catalog.namespaces.keys() {
            let std::ops::ControlFlow::Continue(namespace_claims) = self.claims_of(*namespace)?
            else {
                return Ok(std::ops::ControlFlow::Break(()));
            };
            retained = self.charge_running_total(retained, &namespace_claims)?;
            claims.extend(namespace_claims);
        }
        Ok(std::ops::ControlFlow::Continue(claims))
    }

    /// Adds the encoded size of `claims` to the pass memory already held by one accumulating read.
    fn charge_running_total(&self, running: u64, claims: &[Claim]) -> Result<u64, JournalError> {
        let memory = crate::derived::parts_memory(claims, None, None)?;
        Ok(self
            .bounds
            .checked_total(
                precision_resource_bounds::ResourceBound::PassMemory,
                running,
                memory,
            )
            .map_err(crate::DerivedError::from)?)
    }

    /// Every retained assertion of one element, in the order of [`Self::retained_claims`].
    ///
    /// A snapshot holding a store reader reads the namespace claims through the element index.
    /// A nested source stop returns `ControlFlow::Break` without assertions.
    ///
    /// # Errors
    /// The refusals of reading the claim rows and index rows of the element.
    pub fn claims_of_element(
        &self,
        element: &precision_claims::Element,
    ) -> Result<std::ops::ControlFlow<(), Vec<Claim>>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let mut claims: Vec<Claim> = self
            .entities
            .iter()
            .flat_map(|file| file.claims().iter())
            .filter(|claim| claim.content().element() == *element)
            .cloned()
            .collect();
        if let Some(reader) = self.reader.as_deref() {
            let encoded = precision_project_format::encode_identity(element)
                .map_err(crate::DerivedError::from)?;
            let std::ops::ControlFlow::Continue(indexed) = crate::derived::read_element_claims(
                reader,
                &crate::derived::ActiveFamilies::read(reader)?,
                &encoded,
                &self.bounds,
            )?
            else {
                return Ok(std::ops::ControlFlow::Break(()));
            };
            let memory = crate::derived::parts_memory(&indexed, None, None)?;
            self.admit_lazy_rows(indexed.len(), memory)?;
            claims.extend(indexed);
        } else {
            let mut retained = 0;
            for namespace in self.catalog.namespaces.keys() {
                let std::ops::ControlFlow::Continue(namespace_claims) =
                    self.claims_of(*namespace)?
                else {
                    return Ok(std::ops::ControlFlow::Break(()));
                };
                retained = self.charge_running_total(retained, &namespace_claims)?;
                claims.extend(
                    namespace_claims
                        .into_iter()
                        .filter(|claim| claim.content().element() == *element),
                );
            }
        }
        Ok(std::ops::ControlFlow::Continue(claims))
    }

    /// Claims of one namespace: the view's copy, or the rows read through the held store reader.
    ///
    /// An absent namespace holds no claims.
    fn claims_of(
        &self,
        namespace: NamespaceId,
    ) -> Result<std::ops::ControlFlow<(), Vec<Claim>>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        match self.catalog.claims(namespace) {
            Ok(Some(claims)) => Ok(std::ops::ControlFlow::Continue(claims.to_vec())),
            Ok(None) => Ok(std::ops::ControlFlow::Continue(Vec::new())),
            Err(crate::DerivedError::ItemsNotLoaded { .. }) => {
                let reader = self.held_reader(namespace, "claims")?;
                let tables = crate::derived::tables_of(reader, namespace)?;
                let std::ops::ControlFlow::Continue(claims) =
                    crate::derived::read_claims(reader, &tables, namespace, &self.bounds)?
                else {
                    return Ok(std::ops::ControlFlow::Break(()));
                };
                let memory = crate::derived::parts_memory(&claims, None, None)?;
                self.admit_lazy_rows(claims.len(), memory)?;
                Ok(std::ops::ControlFlow::Continue(claims))
            }
            Err(other) => Err(other.into()),
        }
    }

    /// Admits the rows one lazy read decoded: their count against the entry count, their encoded size against pass memory.
    fn admit_lazy_rows(&self, entries: usize, memory: u64) -> Result<(), JournalError> {
        self.bounds
            .check(
                precision_resource_bounds::ResourceBound::EntryCount,
                u64::try_from(entries).unwrap_or(u64::MAX),
            )
            .map_err(crate::DerivedError::from)?;
        self.bounds
            .check(precision_resource_bounds::ResourceBound::PassMemory, memory)
            .map_err(crate::DerivedError::from)?;
        Ok(())
    }

    /// A complete lazy part requires the same namespace admission as the initial view.
    ///
    /// # Errors
    /// [`crate::DerivedError::ItemsNotLoaded`] without a reader, or the namespace's retention limit.
    fn held_reader(
        &self,
        namespace: NamespaceId,
        part: &'static str,
    ) -> Result<&(dyn StoreRead + Send + Sync), crate::DerivedError> {
        let reader = self
            .reader
            .as_deref()
            .ok_or(crate::DerivedError::ItemsNotLoaded { namespace, part })?;
        if let Some(hold) = self.retention_hold(namespace) {
            self.bounds.check(hold.limit.bound(), hold.measure)?;
        }
        Ok(reader)
    }

    /// Cache key of a report over `identity` whose analysis read the inputs `witness` names, under this snapshot's
    /// catalogue incarnation.
    #[must_use]
    pub fn cache_key(
        &self,
        identity: CacheIdentity,
        witness: precision_binary_model::InputIdentity,
    ) -> CacheKey {
        CacheKey::builder()
            .identity(identity)
            .incarnation(self.revision.incarnation)
            .witness(witness)
            .build()
    }

    /// Inputs and policy at this snapshot's generation.
    #[must_use]
    pub const fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
    /// Complete retained entity files in canonical subject order.
    #[must_use]
    pub fn entities(&self) -> &[EntityFile] {
        &self.entities
    }
    /// Last committed journal entry represented by the snapshot.
    #[must_use]
    pub const fn sequence(&self) -> Sequence {
        self.sequence
    }
    /// Reads of one namespace, `None` when the catalogue holds no such namespace.
    ///
    /// The view's copy is used when it loaded the reads; otherwise they are read through the held store reader.
    /// A nested source stop returns `ControlFlow::Break` without a certificate.
    ///
    /// # Errors
    /// [`crate::DerivedError::ItemsNotLoaded`] when the reads are stored but the snapshot holds no reader.
    pub fn namespace_reads(
        &self,
        namespace: NamespaceId,
    ) -> Result<std::ops::ControlFlow<(), Option<precision_claims::ReadCertificate>>, JournalError>
    {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        match self.catalog.reads(namespace) {
            Ok(Some(reads)) => Ok(std::ops::ControlFlow::Continue(Some(reads.clone()))),
            Ok(None) => Ok(std::ops::ControlFlow::Continue(None)),
            Err(crate::DerivedError::ItemsNotLoaded { .. }) => {
                let reader = self.held_reader(namespace, "reads")?;
                let tables = crate::derived::tables_of(reader, namespace)?;
                let std::ops::ControlFlow::Continue(observations) =
                    crate::derived::read_observations(reader, &tables, namespace, &self.bounds)?
                else {
                    return Ok(std::ops::ControlFlow::Break(()));
                };
                let reads = precision_claims::ReadCertificate::new(observations);
                let memory = crate::derived::parts_memory(&[], Some(&reads), None)?;
                self.admit_lazy_rows(reads.observations().len(), memory)?;
                Ok(std::ops::ControlFlow::Continue(Some(reads)))
            }
            Err(other) => Err(other.into()),
        }
    }

    /// Reads of one namespace of this snapshot's catalogue.
    ///
    /// # Errors
    /// [`crate::DerivedError::ItemsNotLoaded`] when the catalogue holds no reads for the namespace.
    fn reads_of(
        &self,
        namespace: NamespaceId,
    ) -> Result<std::ops::ControlFlow<(), precision_claims::ReadCertificate>, JournalError> {
        let std::ops::ControlFlow::Continue(reads) = self.namespace_reads(namespace)? else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        Ok(std::ops::ControlFlow::Continue(reads.ok_or_else(|| {
            JournalError::from(crate::DerivedError::ItemsNotLoaded {
                namespace,
                part: "reads",
            })
        })?))
    }

    /// Qualification of one namespace: the view's copy, or the rows read through the held store reader.
    ///
    /// # Errors
    /// [`crate::DerivedError::ItemsNotLoaded`] when the qualification is stored but the snapshot holds no reader.
    fn qualification_of(
        &self,
        namespace: NamespaceId,
    ) -> Result<
        std::ops::ControlFlow<(), Option<precision_claims::NativeQualification>>,
        JournalError,
    > {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        match self.catalog.qualification(namespace) {
            Ok(qualification) => Ok(std::ops::ControlFlow::Continue(qualification.cloned())),
            Err(crate::DerivedError::ItemsNotLoaded { .. }) => {
                let reader = self.held_reader(namespace, "qualification")?;
                let header = self
                    .catalog
                    .namespaces
                    .get(&namespace)
                    .ok_or(crate::DerivedError::ItemsNotLoaded {
                        namespace,
                        part: "qualification",
                    })?
                    .header();
                let tables = crate::derived::tables_of(reader, namespace)?;
                let std::ops::ControlFlow::Continue(qualification) =
                    crate::derived::read_qualification(
                        reader,
                        &tables,
                        namespace,
                        header,
                        &self.bounds,
                    )?
                else {
                    return Ok(std::ops::ControlFlow::Break(()));
                };
                let memory = crate::derived::parts_memory(&[], None, qualification.as_ref())?;
                self.admit_lazy_rows(0, memory)?;
                Ok(std::ops::ControlFlow::Continue(qualification))
            }
            Err(other) => Err(other.into()),
        }
    }

    /// Evidence of the selected current namespace whose stored address is `address`; `None` when no selected
    /// namespace holds that evidence.
    /// A nested source stop returns `ControlFlow::Break` without evidence.
    ///
    /// The stored memo selects the original layout. Its bytes must reproduce the address.
    ///
    /// # Errors
    /// [`crate::DerivedError::EvidenceMemoInconsistent`] for a namespace whose memo disagrees with its qualification.
    /// [`crate::DerivedError::EvidenceMemoMismatch`] for content that does not encode to the stored address.
    pub fn current_evidence(
        &self,
        address: precision_claims::EvidenceAddress,
    ) -> Result<std::ops::ControlFlow<(), Option<precision_claims::NamespaceEvidence>>, JournalError>
    {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        for (namespace, held) in &self.catalog.namespaces {
            let selected = self
                .manifest
                .selected_analysis()
                .iter()
                .any(|selection| selection.namespace == *namespace);
            let Some(memo) = held.evidence() else {
                continue;
            };
            if *held.state() != crate::NamespaceState::Current
                || !selected
                || memo.address() != address
            {
                continue;
            }
            let std::ops::ControlFlow::Continue(qualification) =
                self.qualification_of(*namespace)?
            else {
                return Ok(std::ops::ControlFlow::Break(()));
            };
            let qualification =
                qualification.ok_or(crate::DerivedError::EvidenceMemoInconsistent {
                    namespace: *namespace,
                })?;
            let std::ops::ControlFlow::Continue(reads) = self.reads_of(*namespace)? else {
                return Ok(std::ops::ControlFlow::Break(()));
            };
            let content = precision_claims::NamespaceEvidence {
                namespace: *namespace,
                reads,
                qualification,
            };
            if precision_project_format::encode_verified_evidence(&content, address, None)?
                .is_none()
            {
                return Err(crate::DerivedError::EvidenceMemoMismatch {
                    namespace: *namespace,
                }
                .into());
            }
            return Ok(std::ops::ControlFlow::Continue(Some(content)));
        }
        Ok(std::ops::ControlFlow::Continue(None))
    }

    /// Current review evidence of every conflict, each examined analysis by its stored reference, without files.
    /// A nested source stop returns `ControlFlow::Break` without conflict evidence.
    ///
    /// # Errors
    /// [`JournalError::ConflictParticipantMissing`] for an inconsistent computed participant.
    /// Retention, execution-view and qualification refusals of the catalogue.
    pub fn current_conflicts(
        &self,
    ) -> Result<std::ops::ControlFlow<(), Vec<CurrentConflictEvidence>>, JournalError> {
        self.conflict_evidence(EvidenceFileMode::Omit, |_| true)
    }

    /// The current evidence for one conflict, without preparing files for this or any other review.
    ///
    /// # Errors
    /// The failures of [`Self::current_conflicts`] while resolving this conflict.
    pub fn current_conflict(
        &self,
        id: precision_claims::ConflictId,
    ) -> Result<std::ops::ControlFlow<(), Option<CurrentConflictEvidence>>, JournalError> {
        Ok(self
            .conflict_evidence(EvidenceFileMode::Omit, |candidate| candidate == id)?
            .map_continue(|mut items| items.pop()))
    }

    /// The participant and evidence references used when constructing a human decision.
    ///
    /// The claim embeds these addresses. A verified older memo may name a different physical representation.
    /// The writer checks the same content again under its configured write bounds and the expected revision.
    ///
    /// # Errors
    /// The failures of [`Self::current_conflict`], invalid evidence bytes or an inconsistent memo.
    pub fn conflict_for_resolution(
        &self,
        id: precision_claims::ConflictId,
    ) -> Result<std::ops::ControlFlow<(), Option<CurrentConflictEvidence>>, JournalError> {
        Ok(self
            .conflict_evidence(EvidenceFileMode::Resolution, |candidate| candidate == id)?
            .map_continue(|mut items| items.pop()))
    }

    /// A request can name the address listed before an inline predecessor was split for writing.
    /// Only the snapshot's verified memo for the same namespace can supply that address.
    pub(super) fn matches_review_request(
        &self,
        prepared: Option<&precision_claims::ExaminedAnalysis>,
        requested: Option<&precision_claims::ExaminedAnalysis>,
    ) -> bool {
        if precision_claims::ExaminedAnalysis::same_optional_evidence(prepared, requested) {
            return true;
        }
        let (Some(prepared), Some(requested)) = (prepared, requested) else {
            return false;
        };
        let mut listed = prepared.clone();
        for entry in &mut listed.namespaces {
            let precision_claims::ExaminedNamespaceEntry::Referenced(reference) = entry else {
                return false;
            };
            let Some(memo) = self
                .catalog
                .namespaces
                .get(&reference.namespace)
                .and_then(crate::derived::CatalogNamespace::evidence)
            else {
                return false;
            };
            reference.address = memo.address();
        }
        listed.same_evidence(requested)
    }

    /// Current review evidence with the evidence files of every examined namespace, for a review write.
    /// A nested source stop returns `ControlFlow::Break` without conflict evidence.
    ///
    /// # Errors
    /// The refusals of [`Self::current_conflicts`], the bounded encoding of the evidence files, and
    /// [`crate::DerivedError::EvidenceMemoMismatch`] for evidence that no longer matches its stored address.
    pub fn review_conflicts(
        &self,
    ) -> Result<std::ops::ControlFlow<(), Vec<CurrentConflictEvidence>>, JournalError> {
        self.conflict_evidence(EvidenceFileMode::Include, |_| true)
    }

    /// Current review evidence with one shared participant index over this snapshot.
    pub(super) fn conflict_evidence(
        &self,
        files_mode: EvidenceFileMode,
        requested: impl Fn(precision_claims::ConflictId) -> bool,
    ) -> Result<std::ops::ControlFlow<(), Vec<CurrentConflictEvidence>>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let mut declarations = precision_pass_host::PassBudget::resource_declarations();
        declarations.declare(
            precision_resource_bounds::ResourceBound::PassTimeBudget,
            precision_resource_bounds::BoundRole::Attestation,
        );
        let owner = precision_resource_bounds::ResourceRunOwner::builder()
            .bounds(&self.bounds)
            .declarations(&declarations)
            .build();
        let context = precision_pass_host::PassContext::builder()
            .resources(owner.resources())
            .deadline(precision_pass_host::Deadline::starting_with(
                Arc::clone(&self.clock),
                self.bounds.pass_time_budget(),
            ))
            .build();
        let mut budget = precision_pass_host::PassBudget::new(&context);
        budget.checkpoint().map_err(crate::DerivedError::from)?;
        let resolution = self.resolution();
        let mut conflicts = resolution
            .conflicts()
            .iter()
            .filter(|item| requested(item.id()))
            .peekable();
        if conflicts.peek().is_none() {
            return Ok(std::ops::ControlFlow::Continue(Vec::new()));
        }
        let mut claims = BTreeMap::new();
        for claim in self.current_claims() {
            Self::charge_evidence(&claim, &mut budget)?;
            claims.insert(claim.id(), claim);
        }
        let std::ops::ControlFlow::Continue(owners) = self.claim_owners()? else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        Self::charge_evidence(&owners, &mut budget)?;
        let mut evidence = Vec::new();
        for conflict in conflicts {
            budget
                .charge::<CurrentConflictEvidence>(0)
                .map_err(crate::DerivedError::from)?;
            let participants = conflict
                .claims()
                .iter()
                .map(|id| {
                    let claim = claims
                        .get(id)
                        .ok_or(JournalError::ConflictParticipantMissing {
                            conflict: conflict.id(),
                            claim: *id,
                        })?;
                    Self::charge_evidence(claim, &mut budget)?;
                    Ok(claim.clone())
                })
                .collect::<Result<Vec<_>, JournalError>>()?;
            let std::ops::ControlFlow::Continue(examined) =
                self.examined_analysis(conflict, &owners, &mut budget, files_mode)?
            else {
                return Ok(std::ops::ControlFlow::Break(()));
            };
            let (analysis, evidence_files) = match examined {
                Some((analysis, files)) => (Some(analysis), files),
                None => (None, Vec::new()),
            };
            let evidence_item = CurrentConflictEvidence::builder()
                .conflict(conflict.clone())
                .policy(self.manifest.policy().for_fact(&conflict.fact()).clone())
                .claims(participants)
                .maybe_analysis(analysis)
                .evidence_files(evidence_files)
                .build();
            evidence.push(evidence_item);
        }
        budget.checkpoint().map_err(crate::DerivedError::from)?;
        owner
            .validate_publication()
            .map_err(precision_pass_host::PassStop::from)
            .map_err(crate::DerivedError::from)?;
        Ok(std::ops::ControlFlow::Continue(evidence))
    }

    fn charge_evidence<T: serde::Serialize>(
        value: &T,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<(), JournalError> {
        let encoded =
            precision_project_format::encode_identity(value).map_err(crate::DerivedError::from)?;
        budget
            .charge::<T>(encoded.len())
            .map_err(crate::DerivedError::from)?;
        Ok(())
    }

    /// The examined analysis of the conflict, each selected owner by its stored reference.
    ///
    /// Listings use the stored memo. Decisions require the verified write address. Only a writer retains the files.
    fn examined_analysis(
        &self,
        conflict: &precision_claims::Conflict,
        owners: &BTreeMap<precision_claims::ClaimId, std::collections::BTreeSet<NamespaceId>>,
        budget: &mut precision_pass_host::PassBudget<'_>,
        files_mode: EvidenceFileMode,
    ) -> Result<std::ops::ControlFlow<(), Option<ExaminedEvidence>>, JournalError> {
        let mut namespaces = Vec::new();
        let mut files = Vec::new();
        for (namespace, held) in &self.catalog.namespaces {
            if *held.state() != crate::NamespaceState::Current
                || !self
                    .manifest
                    .selected_analysis()
                    .iter()
                    .any(|selection| selection.namespace == *namespace)
                || !conflict.claims().iter().any(|claim| {
                    owners
                        .get(claim)
                        .is_some_and(|scopes| scopes.contains(namespace))
                })
            {
                continue;
            }
            let read_revision =
                held.read_revision()
                    .ok_or(crate::DerivedError::MissingExecutionView {
                        namespace: *namespace,
                    })?;
            let std::ops::ControlFlow::Continue(qualification) =
                self.qualification_of(*namespace)?
            else {
                return Ok(std::ops::ControlFlow::Break(()));
            };
            let qualification = qualification.ok_or(crate::DerivedError::MissingQualification {
                namespace: *namespace,
            })?;
            let std::ops::ControlFlow::Continue(reads) = self.reads_of(*namespace)? else {
                return Ok(std::ops::ControlFlow::Break(()));
            };
            for observation in reads.observations() {
                Self::charge_evidence(observation, budget)?;
            }
            for reference in qualification.references() {
                Self::charge_evidence(reference, budget)?;
            }
            budget
                .charge::<precision_claims::ExaminedNamespaceReference>(0)
                .map_err(crate::DerivedError::from)?;
            let memo = held
                .evidence()
                .ok_or(crate::DerivedError::EvidenceMemoInconsistent {
                    namespace: *namespace,
                })?;
            let address = if files_mode == EvidenceFileMode::Omit {
                memo.address()
            } else {
                let content = precision_claims::NamespaceEvidence {
                    namespace: *namespace,
                    reads,
                    qualification,
                };
                let encoded = precision_project_format::encode_verified_evidence(
                    &content,
                    memo.address(),
                    (files_mode == EvidenceFileMode::Include).then_some(&self.bounds),
                )?
                .ok_or(crate::DerivedError::EvidenceMemoMismatch {
                    namespace: *namespace,
                })?;
                if files_mode == EvidenceFileMode::Include {
                    files.extend(encoded.files().cloned());
                }
                encoded.root().address()
            };
            namespaces.push(precision_claims::ExaminedNamespaceEntry::Referenced(
                precision_claims::ExaminedNamespaceReference::builder()
                    .namespace(*namespace)
                    .digest(memo.digest())
                    .realisation(held.recipe().realisation().digest()?)
                    .read_revision(read_revision)
                    .address(address)
                    .build(),
            ));
        }
        if namespaces.is_empty() {
            return Ok(std::ops::ControlFlow::Continue(None));
        }
        budget
            .charge::<precision_claims::ExaminedAnalysis>(0)
            .map_err(crate::DerivedError::from)?;
        let examined = precision_claims::ExaminedAnalysis::builder()
            .revision(self.revision)
            .namespaces(namespaces)
            .build();
        examined.validate().map_err(crate::DerivedError::from)?;
        Ok(std::ops::ControlFlow::Continue(Some((examined, files))))
    }
    /// Pure arbitration over this snapshot's retained claims, input set and policy.
    #[must_use]
    pub fn resolution(&self) -> Resolution {
        resolve(
            &self.current_claims,
            self.manifest.policy(),
            self.manifest.inputs(),
        )
    }

    /// [`Self::resolution`] under the caller's `checkpoint`.
    ///
    /// # Errors
    ///
    /// The first refusal of `checkpoint`.
    pub fn resolution_checked<E>(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Resolution, E> {
        resolve_checked(
            &self.current_claims,
            self.manifest.policy(),
            self.manifest.inputs(),
            checkpoint,
        )
    }
}
