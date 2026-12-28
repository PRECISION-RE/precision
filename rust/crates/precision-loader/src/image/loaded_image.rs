use bon::Builder;
use precision_binary_model::{InputIdentity, RelativeVirtualAddress, StageMapping, VirtualAddress};

use crate::configuration::LoadConfiguration;
use crate::exports::ExportTable;
use crate::imports::ImportedModule;
use crate::relocations::Relocation;
use crate::sections::Section;
use crate::tls::TlsDirectory;
use precision_binary_model::Machine;

/// An image as its file describes it: where it loads, what it holds and what it needs.
///
/// The image is anchored on the SHA256 identity of its original bytes.
/// Built with [`LoadedImage::builder`].
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct LoadedImage {
    identity: InputIdentity,
    machine: Machine,
    image_base: VirtualAddress,
    entry_point: Option<RelativeVirtualAddress>,
    sections: Vec<Section>,
    mapping: StageMapping,
    imports: Vec<ImportedModule>,
    exports: Option<ExportTable>,
    relocations: Vec<Relocation>,
    tls: Option<TlsDirectory>,
    load_configuration: Option<LoadConfiguration>,
}

impl LoadedImage {
    /// Identity of the bytes the image was read from.
    #[must_use]
    pub const fn identity(&self) -> InputIdentity {
        self.identity
    }

    /// Processor family the image is built for.
    #[must_use]
    pub const fn machine(&self) -> Machine {
        self.machine
    }

    /// Address the image prefers to be loaded at.
    #[must_use]
    pub const fn image_base(&self) -> VirtualAddress {
        self.image_base
    }

    /// Where execution starts, `None` for an image without entry point.
    #[must_use]
    pub const fn entry_point(&self) -> Option<RelativeVirtualAddress> {
        self.entry_point
    }

    /// The sections, in the order of the section table.
    #[must_use]
    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// The section called `name`, the first one when several share the name.
    #[must_use]
    pub fn section_named(&self, name: &str) -> Option<&Section> {
        self.sections
            .iter()
            .find(|section| section.name().as_str() == name)
    }

    /// The mapping between the bytes of the file and the addresses of the loaded image.
    #[must_use]
    pub const fn mapping(&self) -> &StageMapping {
        &self.mapping
    }

    /// The modules the image imports from, in the order of the import table.
    #[must_use]
    pub fn imports(&self) -> &[ImportedModule] {
        &self.imports
    }

    /// The symbols the image exports, `None` for an image without export table.
    #[must_use]
    pub const fn exports(&self) -> Option<&ExportTable> {
        self.exports.as_ref()
    }

    /// The places the loader adjusts when the image is not loaded at its preferred base.
    #[must_use]
    pub fn relocations(&self) -> &[Relocation] {
        &self.relocations
    }

    /// The thread local storage directory, `None` for an image without one.
    #[must_use]
    pub const fn tls(&self) -> Option<&TlsDirectory> {
        self.tls.as_ref()
    }

    /// The load configuration, `None` for an image without one.
    #[must_use]
    pub const fn load_configuration(&self) -> Option<&LoadConfiguration> {
        self.load_configuration.as_ref()
    }

    /// The bytes of `section` in `input`, the file the image was read from.
    ///
    /// Returns only bytes retained in the file; virtual zero fill has no file bytes.
    /// A range beyond the input gives no bytes.
    #[must_use]
    pub fn section_bytes<'a>(&self, input: &'a [u8], section: &Section) -> &'a [u8] {
        let Some(range) = section.file_range() else {
            return &[];
        };
        let (Ok(start), Ok(end)) = (
            usize::try_from(range.start().get()),
            usize::try_from(range.end_exclusive()),
        ) else {
            return &[];
        };
        input.get(start..end).unwrap_or_default()
    }

    /// File-backed bytes from `address` to the end of its section's raw data.
    #[must_use]
    pub fn mapped_bytes_at<'a>(
        &self,
        input: &'a [u8],
        address: VirtualAddress,
    ) -> Option<&'a [u8]> {
        self.matching_bytes_at(input, address, |_| true)
    }

    /// File-backed bytes at an address in a section declaring executable permission.
    #[must_use]
    pub fn executable_bytes_at<'a>(
        &self,
        input: &'a [u8],
        address: VirtualAddress,
    ) -> Option<&'a [u8]> {
        self.matching_bytes_at(input, address, |section| section.permissions().executable())
    }

    fn matching_bytes_at<'a>(
        &self,
        input: &'a [u8],
        address: VirtualAddress,
        accepts: impl Fn(&Section) -> bool,
    ) -> Option<&'a [u8]> {
        self.sections
            .iter()
            .filter(|section| accepts(section))
            .find_map(|section| {
                let offset = section.runtime_range().offset_of(address)?;
                self.section_bytes(input, section)
                    .get(usize::try_from(offset).ok()?..)
                    .filter(|remaining| !remaining.is_empty())
            })
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{
        AddressRange, FileOffset, InputIdentity, StageMapping, VirtualAddress,
    };

    use super::{LoadedImage, Machine};
    use crate::LoaderBudget;
    use crate::sections::{Section, SectionName, SectionPermissions};
    use crate::testing::loading_context;
    use precision_resource_bounds::ResourceBounds;

    fn section_name(field: &[u8]) -> SectionName {
        let bounds = ResourceBounds::default();
        let context = loading_context(bounds);
        SectionName::from_field(field, &LoaderBudget::new(&context)).unwrap()
    }

    fn section(name: &[u8], file: Option<(u64, u64)>) -> Section {
        Section::builder()
            .name(section_name(name))
            .runtime_range(
                AddressRange::builder()
                    .start(VirtualAddress::new(0x40_1000))
                    .length(0x100)
                    .build()
                    .unwrap(),
            )
            .maybe_file_range(file.map(|(start, length)| {
                AddressRange::builder()
                    .start(FileOffset::new(start))
                    .length(length)
                    .build()
                    .unwrap()
            }))
            .permissions(
                SectionPermissions::builder()
                    .readable(true)
                    .writable(false)
                    .executable(true)
                    .build(),
            )
            .build()
    }

    fn image(sections: Vec<Section>) -> LoadedImage {
        LoadedImage::builder()
            .identity(InputIdentity::of_content(b""))
            .machine(Machine::I386)
            .image_base(VirtualAddress::new(0x40_0000))
            .sections(sections)
            .mapping(StageMapping::new(Vec::new()).unwrap())
            .imports(Vec::new())
            .relocations(Vec::new())
            .build()
    }

    #[test]
    fn the_bytes_of_a_section_are_its_file_range_of_the_input() {
        let section = section(b".text", Some((2, 3)));
        let image = image(vec![section.clone()]);

        assert_eq!(
            image.section_bytes(&[0, 1, 2, 3, 4, 5, 6], &section),
            [2, 3, 4]
        );
    }

    #[test]
    fn a_section_without_data_in_the_file_has_no_byte() {
        let section = section(b".bss", None);
        let image = image(vec![section.clone()]);

        assert_eq!(image.section_bytes(&[0, 1, 2], &section), &[] as &[u8]);
    }

    #[test]
    fn a_range_the_input_does_not_reach_gives_no_byte() {
        let section = section(b".text", Some((2, 30)));
        let image = image(vec![section.clone()]);

        assert_eq!(image.section_bytes(&[0, 1, 2, 3], &section), &[] as &[u8]);
    }

    #[test]
    fn a_section_is_found_by_name() {
        let image = image(vec![section(b".text", None), section(b".data", None)]);

        assert!(image.section_named(".data").is_some());
        assert!(image.section_named(".rsrc").is_none());
    }

    #[test]
    fn mapped_access_preserves_permissions_and_excludes_zero_fill() {
        let code = section(b".text", Some((2, 3)));
        let data = Section::builder()
            .name(section_name(b".data"))
            .runtime_range(
                AddressRange::builder()
                    .start(VirtualAddress::new(0x40_2000))
                    .length(8)
                    .build()
                    .unwrap(),
            )
            .file_range(
                AddressRange::builder()
                    .start(FileOffset::new(0))
                    .length(2)
                    .build()
                    .unwrap(),
            )
            .permissions(
                SectionPermissions::builder()
                    .readable(true)
                    .writable(true)
                    .executable(false)
                    .build(),
            )
            .build();
        let image = image(vec![code, data]);
        let input = [10, 11, 12, 13, 14];
        assert_eq!(
            image.mapped_bytes_at(&input, VirtualAddress::new(0x40_1001)),
            Some(&input[3..])
        );
        assert_eq!(
            image.executable_bytes_at(&input, VirtualAddress::new(0x40_1001)),
            Some(&input[3..])
        );
        assert_eq!(
            image.mapped_bytes_at(&input, VirtualAddress::new(0x40_2001)),
            Some(&input[1..2])
        );
        assert_eq!(
            image.executable_bytes_at(&input, VirtualAddress::new(0x40_2001)),
            None
        );
        assert_eq!(
            image.mapped_bytes_at(&input, VirtualAddress::new(0x40_2002)),
            None
        );
        assert_eq!(
            image.mapped_bytes_at(&input, VirtualAddress::new(0x40_3000)),
            None
        );
    }
}
