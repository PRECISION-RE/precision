use precision_claims::NamespaceId;
use thiserror::Error;

/// Native reply state inconsistent with original coordinator outcomes.
#[derive(Debug, Error)]
pub(in crate::mapping::derived::native) enum NativeProjectionError {
    #[error("native completion work does not contain its original item reservation")]
    CompletionWorkMismatch,
    #[error("native response-capacity refusal has no prepaid detail storage")]
    CapacityDetailsMissing,
    #[error("native capacity diagnostic needs {bytes} bytes beyond its proved template")]
    CapacityDiagnosticTemplate { bytes: u64 },
    #[error("native reply initialization is absent")]
    InitializationMissing,
    #[error("native reply has {reserved} item reservations for {completed} outcomes")]
    ItemCount { reserved: usize, completed: usize },
    #[error("native reply reservation {reserved:?} differs from outcome {actual:?}")]
    ItemNamespace {
        reserved: NamespaceId,
        actual: NamespaceId,
    },
    #[error("native successful outcome {namespace:?} has no prepared projection")]
    MissingProjection { namespace: NamespaceId },
    #[error("native successful outcome {namespace:?} has no prospective measurement")]
    SuccessMeasurementMissing { namespace: NamespaceId },
    #[error("native refused outcome {namespace:?} has no prospective measurement")]
    FailureMeasurementMissing { namespace: NamespaceId },
    #[error(
        "native successful outcome {namespace:?} uses {actual} bytes beyond its {reserved} byte reservation"
    )]
    SuccessExceedsReservation {
        namespace: NamespaceId,
        reserved: u64,
        actual: u64,
    },
    #[error("native encoded reply uses {actual} bytes beyond its {reserved} byte reservation")]
    ResponseExceedsReservation { reserved: u64, actual: u64 },
    #[error("native reply retains {count} unused successful projections")]
    ExtraProjection { count: usize },
    #[error("native encoded prefix {current} cannot add {additional} bytes")]
    EncodedPrefixOverflow { current: u64, additional: u64 },
    #[error("native reply completion has {reserved} prepaid slots for {required} results")]
    CompletionCapacity { reserved: usize, required: usize },
}

impl From<NativeProjectionError> for precision_operations::NativeProducerError {
    fn from(cause: NativeProjectionError) -> Self {
        Self::ResponseMeasurement(Box::new(cause))
    }
}
