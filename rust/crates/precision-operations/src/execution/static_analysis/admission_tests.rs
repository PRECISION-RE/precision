use super::*;
use crate::{AnalysisParts, OperationsConfig};
use precision_binary_model::{FileOffset, StageAddress};
use precision_claims::{Element, FactValue, ReturnBehavior};
use precision_decoder::{DecodeError, DecodedInstruction, Decoder};
use precision_pass_host::PassStop;
use precision_project::{OpenAuthority, OpenOptions, OpenOutcome, Project};
use precision_reproducibility::{ArtifactIdentity, ProviderReproducibility};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store_redb::RedbStore;
use precision_version_control::CommitIdentity;
use precision_version_control_gix::GixVersionControl;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Debug)]
struct AdmissionDecoder {
    attestations: Arc<AtomicUsize>,
    artifact: ArtifactIdentity,
}

impl Decoder for AdmissionDecoder {
    fn name(&self) -> &'static str {
        "return-admission-decoder"
    }

    fn reproducibility(&self) -> ProviderReproducibility {
        self.attestations.fetch_add(1, Ordering::SeqCst);
        precision_decoder_iced_x86::IcedDecoder::attested(self.artifact.clone())
            .unwrap()
            .reproducibility()
    }

    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        precision_decoder_iced_x86::IcedDecoder.decode(bytes, address)
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn actual_native_return_preparation_refuses_spent_caller_capacity_before_cache_lookup() {
    for cached in [false, true] {
        for bound in [ResourceBound::EntryCount, ResourceBound::PassMemory] {
            let directory = precision_fixtures::ProjectDirectory::new();
            let options = OpenOptions::builder()
                .create(true)
                .identity(CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap())
                .build();
            let authority = OpenAuthority::new(&options)
                .unwrap()
                .continue_value()
                .expect("the opening authority must be admitted");
            let std::ops::ControlFlow::Continue(OpenOutcome::Opened { project, .. }) =
                Project::<RedbStore, GixVersionControl>::open(
                    directory.root(),
                    GixVersionControl::open(directory.root()).unwrap(),
                    options,
                    &authority.memory(),
                    &|| authority.checkpoint(),
                )
                .unwrap()
            else {
                panic!("the project must open");
            };
            let attestations = Arc::new(AtomicUsize::new(0));
            let artifact = ArtifactIdentity::new("native-return-admission-fixture").unwrap();
            let bounds = ResourceBounds::default();
            let std::ops::ControlFlow::Continue(operations) = Operations::builder()
                .project(*project)
                .parts(
                    AnalysisParts::builder()
                        .loader(Arc::new(
                            precision_loader_object::ObjectLoader::attested(artifact.clone())
                                .unwrap(),
                        ))
                        .primary_decoder(Arc::new(AdmissionDecoder {
                            attestations: Arc::clone(&attestations),
                            artifact: artifact.clone(),
                        }))
                        .secondary_decoder(Arc::new(precision_decoder_yaxpeax_x86::YaxpeaxDecoder))
                        .native_analysis_artifact(artifact)
                        .build(),
                )
                .config(OperationsConfig::builder().bounds(bounds).build())
                .context(authority.context())
                .build()
                .unwrap()
            else {
                panic!("the operations construction stopped");
            };
            let path = directory.root().join("return-admission.exe");
            std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
            let actor = precision_fixtures::human("return-admission", "alice");
            let std::ops::ControlFlow::Continue(loaded) =
                operations.load_input(&path, &actor).unwrap()
            else {
                panic!("the input loading stopped");
            };
            let input = loaded.image().identity();
            assert!(
                operations
                    .decide_fact(
                        Element::new(input, StageAddress::FileImage(FileOffset::new(0x210))),
                        FactValue::NoReturn {
                            behavior: ReturnBehavior::DoesNotReturn,
                        },
                        &actor,
                    )
                    .unwrap()
                    .is_continue()
            );
            if cached {
                assert!(
                    operations
                        .analyze_static_cached(input, &[], 4)
                        .unwrap()
                        .is_continue()
                );
            }
            let std::ops::ControlFlow::Continue(snapshot) = operations
                .project()
                .journal()
                .arbitration_snapshot()
                .unwrap()
            else {
                panic!("the snapshot stopped");
            };
            let loaded = operations
                .image(input)
                .unwrap()
                .continue_value()
                .expect("the image lookup must complete");
            let (_owner, context) = operations.retention_scope();
            let mut budget = PassBudget::new(&context);
            if bound == ResourceBound::EntryCount {
                budget.charge_entries(bounds.limit(bound)).unwrap();
            } else {
                budget
                    .charge_payload(usize::try_from(bounds.limit(bound)).unwrap())
                    .unwrap();
            }
            let before = attestations.load(Ordering::SeqCst);
            let outcome = operations.execute_native_with(
                crate::native::NativeExecutionInput::builder()
                    .loaded(&loaded)
                    .snapshot(&snapshot)
                    .additional_entries(&[])
                    .minimum_string_characters(4)
                    .build(),
                Some(&mut budget),
                |_, _| Ok(std::ops::ControlFlow::Continue(())),
            );
            let OperationError::Pass(failure) = outcome.unwrap_err() else {
                panic!("expected hosted resource refusal");
            };
            assert!(
                matches!(failure.kind(), precision_pass_host::PassFailureKind::Stopped(
                PassStop::Bound(ResourceBoundError::LimitReached { bound: actual, .. })) if *actual == bound)
            );
            assert_eq!(
                attestations.load(Ordering::SeqCst),
                before,
                "a spent return-fact scope must refuse before provider identity and cache lookup"
            );
        }
    }
}
