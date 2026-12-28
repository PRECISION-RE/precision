use thiserror::Error;

/// A list that ends at a zero entry reaches the end of its section without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the list at {relative:#x} reaches the end of its section without a terminator")]
pub(in crate::reader) struct UnterminatedList {
    pub(in crate::reader) relative: u32,
}
