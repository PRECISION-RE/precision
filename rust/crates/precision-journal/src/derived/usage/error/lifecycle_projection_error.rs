/// A validated source cannot provide the requested lifecycle projection.
#[derive(Debug, thiserror::Error)]
pub(in crate::derived::usage) enum LifecycleProjectionError {
    #[error("validated source delivered no lifecycle root")]
    MissingRoot,
    #[error("validated lifecycle field {field} is not an object")]
    NotObject { field: &'static str },
    #[error("validated lifecycle source omitted {field}")]
    Missing { field: &'static str },
}
