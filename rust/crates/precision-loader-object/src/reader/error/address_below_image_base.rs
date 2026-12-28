use thiserror::Error;

/// A table of the image holds an address that precedes the image base, so it names no position of the image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the address {address:#x} precedes the image base {image_base:#x}")]
pub(in crate::reader) struct AddressBelowImageBase {
    pub(in crate::reader) address: u32,
    pub(in crate::reader) image_base: u32,
}
