use super::error::SectionCodeError;
use precision_binary_model::VirtualAddress;
use precision_loader::{LoadedImage, Section};

/// The bytes of a section as they sit in the file, with the address of the first one in the loaded image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionCode<'a> {
    start: VirtualAddress,
    bytes: &'a [u8],
}

impl<'a> SectionCode<'a> {
    /// The bytes `input` holds for `section` of `image`.
    ///
    /// The runtime bytes of a section beyond its raw data are zeros in memory and nothing in the file; they are not
    /// code and are not part of the result.
    #[must_use]
    pub fn of(image: &LoadedImage, input: &'a [u8], section: &Section) -> Self {
        Self {
            start: section.runtime_range().start(),
            bytes: image.section_bytes(input, section),
        }
    }

    /// The bytes of the section named `name`.
    ///
    /// # Errors
    ///
    /// [`SectionCodeError::NoSuchSection`] when the image has no section of that name.
    pub fn named(
        image: &LoadedImage,
        input: &'a [u8],
        name: &str,
    ) -> Result<Self, SectionCodeError> {
        let section = image
            .section_named(name)
            .ok_or_else(|| SectionCodeError::NoSuchSection {
                name: name.to_owned(),
            })?;
        Ok(Self::of(image, input, section))
    }

    /// Address of the first byte in the loaded image.
    #[must_use]
    pub const fn start(&self) -> VirtualAddress {
        self.start
    }

    /// The bytes.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }
}
