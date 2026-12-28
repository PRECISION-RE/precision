use std::collections::BTreeMap;

use super::blob::Blob;
use super::section_spec::SectionSpec;

/// Address the synthetic images prefer to be loaded at.
pub(crate) const IMAGE_BASE: u32 = 0x0040_0000;

/// Alignment of the data of a section in the file.
pub(crate) const FILE_ALIGNMENT: usize = 0x200;

/// Alignment of a section in memory.
const SECTION_ALIGNMENT: u32 = 0x1000;

/// Offset of the NT headers in the file.
const NT_HEADERS_OFFSET: usize = 0x80;

/// Size of the optional header of a PE32 image: 96 bytes of fields and 16 data directories of 8 bytes.
const OPTIONAL_HEADER_SIZE: usize = 224;

/// Size of the headers once padded to the file alignment.
const HEADERS_SIZE: usize = 0x200;

/// Size of the section header.
const SECTION_HEADER_SIZE: usize = 40;

/// Magic of the optional header of a PE32 image.
const OPTIONAL_MAGIC_PE32: u16 = 0x010b;

/// A PE32 image assembled from the sections and the data directories a test gives it.
#[derive(Debug, Clone)]
pub(crate) struct ImageBuilder {
    sections: Vec<SectionSpec>,
    directories: BTreeMap<usize, (u32, u32)>,
    entry_point: u32,
    machine: u16,
    optional_magic: u16,
    headers_size: usize,
}

impl ImageBuilder {
    pub(crate) fn new() -> Self {
        Self {
            sections: Vec::new(),
            directories: BTreeMap::new(),
            entry_point: 0,
            machine: object::pe::IMAGE_FILE_MACHINE_I386.0,
            optional_magic: OPTIONAL_MAGIC_PE32,
            headers_size: HEADERS_SIZE,
        }
    }

    pub(crate) fn section(mut self, section: SectionSpec) -> Self {
        self.sections.push(section);
        self
    }

    pub(crate) fn directory(mut self, index: usize, rva: u32, size: u32) -> Self {
        self.directories.insert(index, (rva, size));
        self
    }

    pub(crate) fn entry_point(mut self, rva: u32) -> Self {
        self.entry_point = rva;
        self
    }

    pub(crate) fn machine(mut self, machine: u16) -> Self {
        self.machine = machine;
        self
    }

    pub(crate) fn optional_magic(mut self, magic: u16) -> Self {
        self.optional_magic = magic;
        self
    }

    pub(crate) fn headers_size(mut self, size: usize) -> Self {
        self.headers_size = size;
        self
    }

    /// The bytes of the file.
    pub(crate) fn build(&self) -> Vec<u8> {
        let mut file = Blob::new();
        file.bytes_at(0, b"MZ");
        file.dword(0x3c, u32::try_from(NT_HEADERS_OFFSET).unwrap_or_default());
        file.bytes_at(NT_HEADERS_OFFSET, b"PE\0\0");

        let header = NT_HEADERS_OFFSET + 4;
        file.word(header, self.machine);
        file.word(
            header + 2,
            u16::try_from(self.sections.len()).unwrap_or_default(),
        );
        file.word(
            header + 16,
            u16::try_from(OPTIONAL_HEADER_SIZE).unwrap_or_default(),
        );
        file.word(header + 18, 0x0102);

        let optional = header + 20;
        file.word(optional, self.optional_magic);
        file.dword(optional + 16, self.entry_point);
        file.dword(optional + 28, IMAGE_BASE);
        file.dword(optional + 32, SECTION_ALIGNMENT);
        file.dword(
            optional + 36,
            u32::try_from(FILE_ALIGNMENT).unwrap_or_default(),
        );
        file.dword(optional + 56, self.size_of_image());
        file.dword(
            optional + 60,
            u32::try_from(self.headers_size).unwrap_or_default(),
        );
        file.word(optional + 68, 3);
        file.dword(optional + 92, 16);
        for (index, (rva, size)) in &self.directories {
            let entry = optional + 96 + index * 8;
            file.dword(entry, *rva);
            file.dword(entry + 4, *size);
        }

        let table = optional + OPTIONAL_HEADER_SIZE;
        let mut raw_offset = self.headers_size;
        for (index, section) in self.sections.iter().enumerate() {
            let raw_size = section.data.len().div_ceil(FILE_ALIGNMENT) * FILE_ALIGNMENT;
            let entry = table + index * SECTION_HEADER_SIZE;
            let mut name = [0_u8; 8];
            for (slot, byte) in name.iter_mut().zip(section.name.bytes()) {
                *slot = byte;
            }
            file.bytes_at(entry, &name);
            file.dword(entry + 8, section.virtual_size);
            file.dword(entry + 12, section.rva);
            file.dword(entry + 16, u32::try_from(raw_size).unwrap_or_default());
            file.dword(
                entry + 20,
                if raw_size == 0 {
                    0
                } else {
                    u32::try_from(raw_offset).unwrap_or_default()
                },
            );
            file.dword(entry + 36, section.characteristics);
            file.bytes_at(raw_offset, &section.data);
            if raw_size > 0 {
                file.bytes_at(raw_offset + raw_size - 1, &[0]);
            }
            raw_offset += raw_size;
        }
        file.bytes_at(raw_offset.max(self.headers_size).saturating_sub(1), &[0]);
        file.into_bytes()
    }

    fn size_of_image(&self) -> u32 {
        self.sections
            .iter()
            .map(|section| section.rva + section.virtual_size.max(1))
            .max()
            .unwrap_or(SECTION_ALIGNMENT)
            .next_multiple_of(SECTION_ALIGNMENT)
    }
}
