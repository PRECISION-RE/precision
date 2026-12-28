use object::LittleEndian as LE;
use object::pe::{
    IMAGE_NT_OPTIONAL_HDR32_MAGIC, IMAGE_NT_OPTIONAL_HDR64_MAGIC, ImageSectionHeader,
};
use object::pod;
use object::read::pe::{PeFile32, SectionTable, optional_header_magic};
use precision_binary_model::{RelativeVirtualAddress, VirtualAddress};
use precision_loader::{ImagePart, LoadError, LoaderBudget, SectionName};
use precision_pass_host::PassContext;
use precision_resource_bounds::{ResourceBound, ResourceRun};

use super::constants::ADDRESS_WIDTH_BYTES;
use super::error::{
    AddressBelowImageBase, AddressNotInSection, UnknownOptionalHeaderMagic, UnterminatedList,
};
use super::failures::{malformed, not_an_image};

/// Borrowed image headers and bytes under one shared loading context and allocation budget.
#[derive(Debug)]
pub(crate) struct ImageReader<'data> {
    input: &'data [u8],
    file: PeFile32<'data>,
    sections: SectionTable<'data>,
    resources: &'data ResourceRun,
    budget: LoaderBudget<'data>,
}

impl<'data> ImageReader<'data> {
    /// Parses the headers of `input`, borrowing scratch space only for implicit section lengths.
    ///
    /// # Errors
    ///
    /// [`LoadError::Bound`] for oversized input; [`LoadError::Unsupported64Bit`] for a PE32+ image.
    /// [`LoadError::NotAnImage`] for input that is not a PE32 image.
    /// [`LoadError::Context`] for a spent caller deadline.
    pub(crate) fn open(
        input: &'data [u8],
        context: &'data PassContext,
        scratch: &'data mut Vec<ImageSectionHeader>,
    ) -> Result<Self, LoadError> {
        let resources = context.resources();
        context.checkpoint()?;
        resources.check(ResourceBound::InputSize, input.len() as u64)?;
        let magic = optional_header_magic(input).map_err(not_an_image)?;
        if magic == IMAGE_NT_OPTIONAL_HDR64_MAGIC {
            return Err(LoadError::Unsupported64Bit);
        }
        if magic != IMAGE_NT_OPTIONAL_HDR32_MAGIC {
            return Err(not_an_image(UnknownOptionalHeaderMagic { magic }));
        }
        let file = PeFile32::parse(input).map_err(not_an_image)?;
        resources.check(ResourceBound::EntryCount, file.section_table().len() as u64)?;
        let budget = LoaderBudget::new(context);
        let sections = backed_sections(&file, &budget, scratch)?;
        Ok(Self {
            input,
            file,
            sections,
            resources,
            budget,
        })
    }

    pub(crate) fn checkpoint(&self) -> Result<(), LoadError> {
        self.budget.checkpoint()
    }

    pub(crate) fn charge_payload(&self, length: usize) -> Result<(), LoadError> {
        self.budget.charge_payload(length)
    }

    pub(crate) fn reserve<T>(
        &self,
        vector: &mut Vec<T>,
        additional: usize,
    ) -> Result<(), LoadError> {
        self.budget.reserve(vector, additional)
    }

    pub(crate) fn push<T>(&self, vector: &mut Vec<T>, value: T) -> Result<(), LoadError> {
        self.budget.push(vector, value)
    }

    pub(crate) fn text(&self, bytes: &[u8]) -> Result<String, LoadError> {
        self.budget.text(bytes)
    }

    pub(crate) fn section_name(&self, field: &[u8]) -> Result<SectionName, LoadError> {
        SectionName::from_field(field, &self.budget)
    }

    pub(crate) fn text_length(&self, bytes: &[u8]) -> Result<usize, LoadError> {
        self.budget.text_length(bytes)
    }

    pub(crate) fn join_text(&self, parts: &[&[u8]]) -> Result<String, LoadError> {
        self.budget.join_text(parts)
    }

    /// The bytes of the input.
    pub(crate) const fn input(&self) -> &'data [u8] {
        self.input
    }

    /// The bounds applied to sizes and counts read from the input.
    pub(crate) const fn resources(&self) -> &'data ResourceRun {
        self.resources
    }

    /// The headers as `object` parsed them.
    pub(crate) const fn file(&self) -> &PeFile32<'data> {
        &self.file
    }

    /// The table shared by the image mapping and all directory readers.
    pub(crate) const fn section_table(&self) -> SectionTable<'data> {
        self.sections
    }

    /// The address the image prefers to be loaded at.
    pub(crate) fn image_base(&self) -> u32 {
        self.file.nt_headers().optional_header.image_base.get(LE)
    }

    /// The address of `relative` in the image loaded at its preferred base.
    pub(crate) fn address_of(&self, relative: u32) -> Result<VirtualAddress, LoadError> {
        Ok(VirtualAddress::from_relative(
            VirtualAddress::new(u64::from(self.image_base())),
            RelativeVirtualAddress::new(relative),
        )?)
    }

    /// The position relative to the image base of the address `address` a table of `part` holds.
    ///
    /// # Errors
    ///
    /// [`LoadError::Malformed`] when the address precedes the image base.
    pub(crate) fn relative_of(&self, part: ImagePart, address: u32) -> Result<u32, LoadError> {
        let image_base = self.image_base();
        address.checked_sub(image_base).ok_or_else(|| {
            malformed(part)(AddressBelowImageBase {
                address,
                image_base,
            })
        })
    }

    /// Backed section bytes from the relative address of a table of `part`.
    ///
    /// # Errors
    ///
    /// [`LoadError::Malformed`] when no section holds the position or its data is not in the file.
    pub(crate) fn data_at(&self, part: ImagePart, relative: u32) -> Result<&'data [u8], LoadError> {
        self.section_table()
            .pe_data_at(self.input, relative)
            .ok_or_else(|| malformed(part)(AddressNotInSection { relative }))
    }

    /// The file offset of the relative address `relative`, `None` when no section holds it.
    pub(crate) fn file_offset_of(&self, relative: u32) -> Option<u64> {
        self.section_table()
            .pe_file_range_at(relative)
            .map(|(offset, _)| u64::from(offset))
    }

    /// The entries of the list of 32-bit values at `relative` that ends at a zero entry, in a table of `part`.
    ///
    /// # Errors
    ///
    /// [`LoadError::Malformed`] for a list without a backed terminator.
    /// The errors of [`ImageReader::data_at`] and shared allocation admission.
    pub(crate) fn zero_terminated_list(
        &self,
        part: ImagePart,
        relative: u32,
        limit: impl Fn(u64) -> Result<(), LoadError>,
    ) -> Result<Vec<u32>, LoadError> {
        let data = self.data_at(part, relative)?;
        let mut entries = Vec::new();
        for chunk in data.as_chunks::<ADDRESS_WIDTH_BYTES>().0 {
            let entry = u32::from_le_bytes(*chunk);
            if entry == 0 {
                return Ok(entries);
            }
            limit(entries.len() as u64 + 1)?;
            self.push(&mut entries, entry)?;
        }
        Err(malformed(part)(UnterminatedList { relative }))
    }
}

/// A section with a zero virtual size can still contain a directory on disk.
///
/// The library limits directory reads to the lesser of the raw and virtual lengths.
/// Use the raw length for an omitted virtual size, preserving every explicit limit.
/// Only the table needs a private copy. All offsets still address the original input.
fn backed_sections<'data>(
    file: &PeFile32<'data>,
    budget: &LoaderBudget<'_>,
    scratch: &'data mut Vec<ImageSectionHeader>,
) -> Result<SectionTable<'data>, LoadError> {
    let table = file.section_table();
    scratch.clear();
    for header in table.iter() {
        budget.checkpoint()?;
        if header.virtual_size.get(LE) == 0 && header.size_of_raw_data.get(LE) != 0 {
            budget.reserve(scratch, table.len())?;
            scratch.extend_from_slice(table.iter().as_slice());
            break;
        }
    }
    if scratch.is_empty() {
        return Ok(table);
    }
    for header in scratch.iter_mut() {
        budget.checkpoint()?;
        if header.virtual_size.get(LE) == 0 {
            header.virtual_size = header.size_of_raw_data;
        }
    }
    SectionTable::parse(
        &file.nt_headers().file_header,
        pod::bytes_of_slice(scratch),
        0,
    )
    .map_err(malformed(ImagePart::SectionTable))
}
