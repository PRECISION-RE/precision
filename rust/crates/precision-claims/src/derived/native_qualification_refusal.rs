use precision_binary_model::DecodeError;
use precision_binary_model::{StageMappingError, VirtualAddress};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Per-instruction evidence refusal, independent of raw candidate retention.
#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize, Deserialize, WireModel, WireSource)]
#[serde(tag = "cause", rename_all = "snake_case")]
#[wire(view = NativeQualificationRefusalView)]
#[wire_source(error = NativeQualificationRefusalSourceError, constructed, buffered_error = NativeQualificationRefusalBufferedSourceError)]
pub enum NativeQualificationRefusal {
    /// Caller candidate has no independent declared-entry reachability.
    #[error("native candidate root has no independent reachability")]
    UnprovenRoot {
        /// Actual candidate address.
        address: VirtualAddress,
    },
    /// Rooted bytes could not be decoded.
    #[error("native instruction decoding refused")]
    Decode {
        /// Actual instruction.
        address: VirtualAddress,
        /// Original decoder cause.
        #[source]
        source: DecodeError,
    },
    /// Runtime evidence has no actual backed file counterpart.
    #[error("native reference mapping refused")]
    Mapping {
        /// Actual instruction.
        address: VirtualAddress,
        /// Original mapping cause.
        #[source]
        source: StageMappingError,
    },
    /// Instruction extent exceeds its actual backing.
    #[error("native instruction length is invalid")]
    InvalidLength {
        /// Actual instruction.
        address: VirtualAddress,
        /// Decoded extent.
        length: u8,
        /// Available backed bytes.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        available: usize,
    },
    /// Continuation cannot be represented.
    #[error("native instruction continuation overflows")]
    AddressOverflow {
        /// Actual instruction.
        address: VirtualAddress,
        /// Decoded extent.
        length: u8,
    },
    /// Decoder has no execution semantics for a continuation proof.
    #[error("native instruction supplies presentation only")]
    PresentationOnly {
        /// Actual instruction.
        address: VirtualAddress,
    },
    /// A mapped immediate has no memory-reference semantics.
    #[error("mapped numeric immediate is not reference proof")]
    Immediate {
        /// Actual instruction.
        address: VirtualAddress,
        /// Unproven interpretation.
        target: VirtualAddress,
    },
    /// Root or branch is outside executable backing.
    #[error("native execution root has no executable backing")]
    NotExecutable {
        /// Actual attempted address.
        address: VirtualAddress,
    },
    /// Instruction bytes cross noncontiguous file mappings.
    #[error("native instruction mapping is not contiguous")]
    Noncontiguous {
        /// Actual instruction.
        address: VirtualAddress,
        /// First mapped byte.
        first: precision_binary_model::FileOffset,
        /// Last mapped byte.
        last: precision_binary_model::FileOffset,
        /// Decoded extent.
        length: u8,
    },
    /// Mapped instruction extent has no complete file backing.
    #[error("native instruction file backing is unavailable")]
    BackingUnavailable {
        /// Actual instruction.
        address: VirtualAddress,
        /// Mapped file origin.
        file_offset: precision_binary_model::FileOffset,
        /// Decoded extent.
        length: u8,
    },
    /// Section backing differs from the mapped instruction bytes.
    #[error("native instruction section and file mapping disagree")]
    BackingMismatch {
        /// Actual instruction.
        address: VirtualAddress,
        /// Mapped file origin.
        file_offset: precision_binary_model::FileOffset,
        /// Decoded extent.
        length: u8,
    },
}
