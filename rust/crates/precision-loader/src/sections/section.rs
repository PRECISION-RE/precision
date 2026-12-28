use bon::Builder;
use precision_binary_model::{AddressRange, FileOffset, VirtualAddress};

use super::section_name::SectionName;
use super::section_permissions::SectionPermissions;

/// A section of an image: where its bytes are in the file, where the loader puts it in memory and what it allows.
///
/// Built with [`Section::builder`].
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct Section {
    name: SectionName,
    runtime_range: AddressRange<VirtualAddress>,
    file_range: Option<AddressRange<FileOffset>>,
    permissions: SectionPermissions,
}

impl Section {
    /// Name of the section.
    #[must_use]
    pub const fn name(&self) -> &SectionName {
        &self.name
    }

    /// Addresses the section covers in the loaded image: from its virtual address, for the larger of its virtual
    /// size and its raw size.
    #[must_use]
    pub const fn runtime_range(&self) -> AddressRange<VirtualAddress> {
        self.runtime_range
    }

    /// Bytes of the section in the file, `None` for a section that holds no data in the file.
    ///
    /// The range is never longer than the runtime range; the runtime bytes beyond it are zeros in memory and
    /// nothing in the file.
    #[must_use]
    pub const fn file_range(&self) -> Option<AddressRange<FileOffset>> {
        self.file_range
    }

    /// Rights the loader gives the section.
    #[must_use]
    pub const fn permissions(&self) -> SectionPermissions {
        self.permissions
    }
}
