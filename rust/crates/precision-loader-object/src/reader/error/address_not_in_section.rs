use thiserror::Error;

/// A table of the image lies at a position no section holds, or whose data the file does not carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the position {relative:#x} lies in no section whose data the file carries")]
pub(in crate::reader) struct AddressNotInSection {
    pub(in crate::reader) relative: u32,
}
