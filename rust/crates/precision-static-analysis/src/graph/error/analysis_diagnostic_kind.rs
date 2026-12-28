use precision_decoder::DecodeError;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Why recursive analysis cannot establish an ordinary instruction at an address.
#[derive(Debug, Error, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum AnalysisDiagnosticKind {
    /// Address has no mapped file-backed bytes.
    #[error("no mapped file-backed bytes")]
    Unmapped,
    /// Reachable bytes belong to a section without an executable flag.
    #[error("section does not declare executable permission")]
    NonExecutable,
    /// Decoder refused the instruction bytes.
    #[error("instruction cannot be decoded")]
    Decode(#[source] DecodeError),
    /// Decoder provides presentation without flow semantics.
    #[error("decoder supplies no typed control flow")]
    MissingSemantics,
    /// Decoded length exceeds the available bytes.
    #[error("instruction exceeds its mapped bytes")]
    InvalidLength,
    /// Instruction continuation exceeds the address space.
    #[error("instruction continuation overflows")]
    AddressOverflow,
    /// Reachable instruction interpretations overlap.
    #[error("overlapping instruction interpretations")]
    Overlap,
    /// The search exhausted its instruction or round allowance.
    ///
    /// Discovery follows references in any order. The address marks where it stopped,
    /// and gives no ordering or count of the entries still missing.
    #[error(
        "function search stopped early. Functions may be missing anywhere in the image. Increase --function-search or --function-search-rounds and run the analysis again"
    )]
    RoutineSearchStopped,
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::AnalysisDiagnosticKind;
    use precision_decoder::DecodeError;

    #[test]
    fn every_instruction_refusal_preserves_its_typed_cause() {
        for failure in [
            AnalysisDiagnosticKind::Unmapped,
            AnalysisDiagnosticKind::NonExecutable,
            AnalysisDiagnosticKind::MissingSemantics,
            AnalysisDiagnosticKind::InvalidLength,
            AnalysisDiagnosticKind::AddressOverflow,
            AnalysisDiagnosticKind::Overlap,
            AnalysisDiagnosticKind::RoutineSearchStopped,
            AnalysisDiagnosticKind::Decode(DecodeError::NoBytes),
            AnalysisDiagnosticKind::Decode(DecodeError::Invalid),
            AnalysisDiagnosticKind::Decode(DecodeError::Truncated),
        ] {
            let encoded = serde_json::to_vec(&failure).unwrap();
            let restored: AnalysisDiagnosticKind = serde_json::from_slice(&encoded).unwrap();
            assert_eq!(format!("{restored:?}"), format!("{failure:?}"));
            assert_eq!(restored.to_string(), failure.to_string());
            match (failure.source(), restored.source()) {
                (Some(original), Some(decoded)) => {
                    assert_eq!(
                        original.downcast_ref::<DecodeError>(),
                        decoded.downcast_ref::<DecodeError>()
                    );
                }
                (None, None) => {}
                _ => panic!("diagnostic source presence must be preserved"),
            }
        }
    }
}
