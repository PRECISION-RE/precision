use thiserror::Error;

/// A durable crash marker repeats one identity with ambiguous multiplicity.
#[derive(Debug, Error)]
#[error("the crash marker repeats {origin} pass {name}")]
pub(crate) struct DuplicateRecordedPass {
    pub(crate) origin: String,
    pub(crate) name: String,
}
