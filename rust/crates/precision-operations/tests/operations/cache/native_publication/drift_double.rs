//! A selected analysis whose output changes under unchanged inputs is drifted: its reproduction stays Pending on the
//! drift cause, and no output is accepted as its baseline without a confirmation.

use super::super::support::{artifact, descriptor, open};
use crate::support::{Workspace, human};
use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, DecodedInstruction, Decoder};
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_journal::{NamespaceState, PendingCause};
use precision_loader_object::ObjectLoader;
use precision_operations::AnalysisParts;
use precision_reproducibility::ProviderReproducibility;
use precision_resource_bounds::ResourceBounds;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Decoder that refuses the indirect jumps of the import thunks while `refuse` is set, and decodes like `IcedDecoder`
/// otherwise, under the same descriptor either way.
#[derive(Debug)]
struct RefusingDecoder {
    refuse: Arc<AtomicBool>,
}

impl Decoder for RefusingDecoder {
    fn name(&self) -> &'static str {
        "iced-x86"
    }

    fn reproducibility(&self) -> ProviderReproducibility {
        ProviderReproducibility::Attested(descriptor("drift-double-decoder"))
    }

    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        if self.refuse.load(Ordering::SeqCst) && bytes.starts_with(&[0xFF, 0x25]) {
            return Err(DecodeError::Invalid);
        }
        IcedDecoder.decode(bytes, address)
    }
}

fn parts(refuse: &Arc<AtomicBool>) -> AnalysisParts {
    AnalysisParts::builder()
        .loader(Arc::new(ObjectLoader::attested(artifact()).unwrap()))
        .primary_decoder(Arc::new(RefusingDecoder {
            refuse: Arc::clone(refuse),
        }))
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .native_analysis_artifact(artifact())
        .build()
}

#[test]
fn a_reproduction_of_changed_output_under_unchanged_inputs_stays_drifted() {
    let workspace = Workspace::new();
    let who = human("drift-double", "alice");
    let refuse = Arc::new(AtomicBool::new(false));
    let operations = open(&workspace, parts(&refuse), ResourceBounds::default());
    let path = workspace.root().join("drift-double.exe");
    std::fs::write(&path, precision_fixtures::import_thunk_image()).unwrap();
    let input = operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading completed")
        .image()
        .identity();
    let produced = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native analysis completed");
    let revision = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("arbitration snapshot completed")
        .revision();
    operations
        .select_native_analysis(input, &[], 4, revision, &who)
        .unwrap()
        .continue_value()
        .expect("native selection completed");
    operations.end_session().unwrap();
    drop(operations);

    refuse.store(true, Ordering::SeqCst);
    let reopened = open(&workspace, parts(&refuse), ResourceBounds::default());
    reopened
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native analysis completed");
    let state = crate::support::complete_status(&reopened)
        .unwrap()
        .catalog
        .namespaces[&produced.namespace]
        .state()
        .clone();
    assert!(
        matches!(
            state,
            NamespaceState::Pending {
                cause: PendingCause::Drift { .. }
            }
        ),
        "a changed output under the same inputs must stay Pending on the drift cause, found {state:?}"
    );
    let results = reopened
        .recompute_selected()
        .unwrap()
        .continue_value()
        .expect("recomputation completed");
    let outcome = results
        .iter()
        .find(|result| result.namespace == produced.namespace)
        .expect("the selected namespace is recomputed")
        .outcome
        .as_ref();
    let refused =
        outcome.expect_err("the coordinator refuses a drifted analysis until it is confirmed");
    assert!(
        matches!(
            refused.as_ref(),
            precision_operations::OperationError::NativeProducer(
                precision_operations::NativeProducerError::Dependency(PendingCause::Drift { .. })
            )
        ),
        "the refusal names the drift cause, found {refused:?}"
    );
}
