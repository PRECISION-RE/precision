use thiserror::Error;

/// The optional header opens with a number no portable executable uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the optional header opens with the unknown number {magic:#x}")]
pub(in crate::reader) struct UnknownOptionalHeaderMagic {
    pub(in crate::reader) magic: u16,
}
