use precision_binary_model::{
    AddressError, ByteCount, ElementCount, ImageStage, StageAddress, StageRange,
};
use precision_claims::FunctionBodyError;
use precision_pass_host::PassStop;

/// Complete backing admission, exact comparison or original pass refusal.
#[derive(Debug, thiserror::Error)]
pub enum FunctionBodyContentError {
    /// The distinguished entry or supplied normalized coverage is invalid.
    #[error("function-body geometry could not be admitted")]
    Geometry(#[from] FunctionBodyError),
    /// A complete supplied range or normalized fragment cannot be represented.
    #[error("function-body backing range could not be represented")]
    Address(#[from] AddressError),
    /// The original deadline or cumulative ledger refuses the operation.
    #[error("function-body content admission stopped")]
    Stopped(#[from] PassStop),
    /// A backing piece names a different image stage.
    #[error("body backing {range:?} has stage {actual:?}, expected {expected:?}")]
    Stage {
        /// Original supplied range.
        range: StageRange,
        /// Original supplied stage.
        actual: ImageStage,
        /// Actual canonical body stage.
        expected: ImageStage,
    },
    /// A supplied range and its complete byte length disagree.
    #[error("body backing {range:?} has {actual:?} bytes")]
    Length {
        /// Complete supplied stage-qualified range.
        range: StageRange,
        /// Actual supplied byte count.
        actual: ByteCount,
    },
    /// Two original pieces disagree over their shared addresses.
    #[error("body backing pieces disagree at {start:?}")]
    Conflict {
        /// First address of the conflicting compared intersection.
        start: StageAddress,
    },
    /// The supplied backing coverage differs from the canonical body.
    #[error("body backing coverage differs from its canonical geometry")]
    Coverage,
    /// A complete backing span cannot be indexed on this host.
    #[error("body backing at {start:?} cannot represent {size:?} bytes")]
    HostSpan {
        /// Actual beginning of the requested fragment.
        start: StageAddress,
        /// Complete requested byte count.
        size: ByteCount,
    },
    /// The summed original backing lengths exceed the byte-count domain.
    #[error("body backing length overflows at {range:?}")]
    TotalSize {
        /// Original range whose addition overflowed the total.
        range: StageRange,
    },
    /// Complete metadata storage cannot be represented on this host.
    #[error("body metadata storage overflows for {elements:?} items of {item_size:?}")]
    StorageSize {
        /// Actual retained metadata item count.
        elements: ElementCount,
        /// Actual storage width of one metadata item.
        item_size: ByteCount,
    },
}
