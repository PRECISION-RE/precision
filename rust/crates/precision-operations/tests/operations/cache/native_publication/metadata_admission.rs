use super::super::support::{artifact, descriptor, open_with_clock};
use super::declaration_metadata::DeclarationMetadata;
use crate::support::{Workspace, human};
use precision_clock::ManualClock;
use precision_fixtures::CountingIcedDecoder;
use precision_operations::{AnalysisParts, OperationError};
use precision_pass_host::PassFailureKind;
use precision_reproducibility::ProviderReproducibility;
use precision_resource_bounds::ResourceBounds;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

#[test]
fn native_metadata_declarations_are_contained_under_the_original_deadline() {
    for qualified in [false, true] {
        for panic in [true, false] {
            let workspace = Workspace::new();
            let enabled = Arc::new(AtomicBool::new(false));
            let clock = Arc::new(ManualClock::new());
            let metadata = DeclarationMetadata {
                enabled: Arc::clone(&enabled),
                calls: AtomicUsize::new(0),
                fail_on: usize::from(qualified),
                panic,
                clock: Arc::clone(&clock),
            };
            let parts = AnalysisParts::builder()
                .loader(Arc::new(
                    precision_loader_object::ObjectLoader::attested(artifact()).unwrap(),
                ))
                .primary_decoder(Arc::new(
                    CountingIcedDecoder::builder()
                        .calls(Arc::new(AtomicUsize::new(0)))
                        .reproducibility(ProviderReproducibility::Attested(descriptor(
                            "metadata-declaration-decoder",
                        )))
                        .build(),
                ))
                .secondary_decoder(Arc::new(precision_decoder_yaxpeax_x86::YaxpeaxDecoder))
                .msvc_metadata(Arc::new(metadata))
                .native_analysis_artifact(artifact())
                .build();
            let operations = open_with_clock(
                &workspace,
                parts,
                ResourceBounds::builder().pass_time_budget_ms(3).build(),
                clock,
            );
            let (path, input) = workspace.write_image("metadata-declaration.exe");
            operations
                .load_input(&path, &human("metadata-admission", "alice"))
                .unwrap()
                .continue_value()
                .expect("input loading must complete");
            let before = crate::support::complete_status(&operations).unwrap();
            enabled.store(true, Ordering::SeqCst);
            let outcome = if qualified {
                operations.produce_native(input, &[], 4).map(|_| ())
            } else {
                operations.analyze_static_cached(input, &[], 4).map(|_| ())
            };
            let OperationError::Pass(failure) =
                outcome.expect_err("declaration failure must refuse the native invocation")
            else {
                panic!("expected a hosted declaration failure");
            };
            if panic {
                assert!(matches!(failure.kind(), PassFailureKind::Panicked { .. }));
            } else {
                assert!(
                    matches!(failure.kind(), PassFailureKind::BudgetExceeded { budget, elapsed }
                    if *budget == std::time::Duration::from_millis(3)
                        && *elapsed == std::time::Duration::from_millis(4))
                );
            }
            let after = crate::support::complete_status(&operations).unwrap();
            assert_eq!(after.revision, before.revision);
            assert_eq!(after.catalog, before.catalog);
            enabled.store(false, Ordering::SeqCst);
            operations
                .produce_native(input, &[], 4)
                .expect("the native run succeeds once the declarations are disabled")
                .continue_value()
                .expect("native production must complete");
            drop(operations);
            assert_eq!(workspace.operations().disabled_at_start(), []);
        }
    }
}
