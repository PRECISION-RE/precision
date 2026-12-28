use precision_binary_model::VirtualAddress;

use super::{Blob, CODE, IMAGE_BASE, ImageBuilder, READ_ONLY_DATA, READ_WRITE_DATA, SectionSpec};

/// Relative address of the code section.
pub(crate) const TEXT_RVA: u32 = 0x1000;

/// Relative address of the read-only data section, which holds every table.
pub(crate) const TABLES_RVA: u32 = 0x2000;

/// Relative address of the writable data section.
pub(crate) const DATA_RVA: u32 = 0x3000;

/// Relative address of the relocation section.
pub(crate) const RELOC_RVA: u32 = 0x4000;

/// Offsets of the tables in the read-only data section.
pub(crate) const IMPORT_OFFSET: u32 = 0x000;
pub(crate) const EXPORT_OFFSET: u32 = 0x200;
pub(crate) const TLS_OFFSET: u32 = 0x400;
pub(crate) const CALLBACKS_OFFSET: u32 = 0x430;
pub(crate) const LOAD_CONFIGURATION_OFFSET: u32 = 0x500;
pub(crate) const SEH_TABLE_OFFSET: u32 = 0x600;

/// First callback of the TLS directory, a virtual address in the code section.
pub(crate) const CALLBACK_ONE: u32 = IMAGE_BASE + TEXT_RVA + 0x100;

/// Second callback of the TLS directory.
pub(crate) const CALLBACK_TWO: u32 = IMAGE_BASE + TEXT_RVA + 0x200;

/// Size of the load configuration directory that reaches the exception handler count.
pub(crate) const SEH_CONFIGURATION_SIZE: u32 = 0x48;

/// What differs between the sample images of the tests.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SampleOptions {
    /// Size the load configuration directory declares for itself.
    pub(crate) load_configuration_size: u32,
    /// Number of handlers the load configuration declares in its table of safe exception handlers.
    pub(crate) safe_handler_count: u32,
    /// Omit the virtual lengths of both sections containing data directories.
    pub(crate) implicit_directory_lengths: bool,
}

impl Default for SampleOptions {
    fn default() -> Self {
        Self {
            load_configuration_size: SEH_CONFIGURATION_SIZE,
            safe_handler_count: 2,
            implicit_directory_lengths: false,
        }
    }
}

/// The virtual address `relative` of the sample image loaded at its preferred base.
pub(crate) fn address(relative: u32) -> VirtualAddress {
    VirtualAddress::new(u64::from(IMAGE_BASE + relative))
}

/// A PE32 image with a code section, a read-only section holding an import table of two modules, an export table of
/// three symbols (one forwarded), a TLS directory with two callbacks and a load configuration with two safe
/// exception handlers, a writable section and a relocation section.
pub(crate) fn sample_image(options: SampleOptions) -> Vec<u8> {
    let rdata = TABLES_RVA;
    let mut tables = Blob::new();
    write_imports(&mut tables, rdata);
    write_exports(&mut tables, rdata);
    write_tls(&mut tables, rdata);
    write_load_configuration(&mut tables, rdata, options);

    let mut relocations = Blob::new();
    relocations
        .dword(0, 0x1000)
        .dword(4, 16)
        .word(8, 0x3010)
        .word(10, 0x3020)
        .dword(16, 0x2000)
        .dword(20, 12)
        .word(24, 0x3004)
        .word(26, 0x2010);
    let relocations_size = u32::try_from(relocations.len()).unwrap_or_default();

    ImageBuilder::new()
        .entry_point(TEXT_RVA)
        .section(SectionSpec {
            name: ".text",
            rva: TEXT_RVA,
            virtual_size: 0x400,
            characteristics: CODE,
            data: vec![0x90; 0x400],
        })
        .section(SectionSpec {
            name: ".rdata",
            rva: TABLES_RVA,
            virtual_size: if options.implicit_directory_lengths {
                0
            } else {
                0x800
            },
            characteristics: READ_ONLY_DATA,
            data: tables.into_bytes(),
        })
        .section(SectionSpec {
            name: ".data",
            rva: DATA_RVA,
            virtual_size: 0x1000,
            characteristics: READ_WRITE_DATA,
            data: vec![0xAA; 0x10],
        })
        .section(SectionSpec {
            name: ".reloc",
            rva: RELOC_RVA,
            virtual_size: if options.implicit_directory_lengths {
                0
            } else {
                0x200
            },
            characteristics: READ_ONLY_DATA,
            data: relocations.into_bytes(),
        })
        .directory(0, rdata + EXPORT_OFFSET, 0x100)
        .directory(1, rdata + IMPORT_OFFSET, 0x3c)
        .directory(5, RELOC_RVA, relocations_size)
        .directory(9, rdata + TLS_OFFSET, 0x18)
        .directory(
            10,
            rdata + LOAD_CONFIGURATION_OFFSET,
            options.load_configuration_size,
        )
        .build()
}

fn write_imports(tables: &mut Blob, rdata: u32) {
    let at = |offset: u32| rdata + IMPORT_OFFSET + offset;
    tables
        .dword(0x00, at(0x80))
        .dword(0x0c, at(0xc0))
        .dword(0x10, at(0xa0))
        .dword(0x14, at(0x100))
        .dword(0x20, at(0x140))
        .dword(0x24, at(0x120))
        .dword(0x80, at(0x180))
        .dword(0x84, 0x8000_0005)
        .dword(0xa0, at(0x180))
        .dword(0xa4, 0x8000_0005)
        .text(0xc0, "kernel32.dll")
        .dword(0x100, at(0x190))
        .dword(0x120, at(0x190))
        .text(0x140, "user32.dll")
        .word(0x180, 0x0123)
        .text(0x182, "ExitProcess")
        .word(0x190, 7)
        .text(0x192, "MessageBoxA");
}

fn write_exports(tables: &mut Blob, rdata: u32) {
    let at = |offset: u32| rdata + EXPORT_OFFSET + offset;
    tables
        .dword((EXPORT_OFFSET + 0x0c) as usize, at(0x80))
        .dword((EXPORT_OFFSET + 0x10) as usize, 1)
        .dword((EXPORT_OFFSET + 0x14) as usize, 3)
        .dword((EXPORT_OFFSET + 0x18) as usize, 2)
        .dword((EXPORT_OFFSET + 0x1c) as usize, at(0x40))
        .dword((EXPORT_OFFSET + 0x20) as usize, at(0x50))
        .dword((EXPORT_OFFSET + 0x24) as usize, at(0x60))
        .dword((EXPORT_OFFSET + 0x40) as usize, TEXT_RVA + 0x10)
        .dword((EXPORT_OFFSET + 0x44) as usize, TEXT_RVA + 0x20)
        .dword((EXPORT_OFFSET + 0x48) as usize, at(0xa0))
        .dword((EXPORT_OFFSET + 0x50) as usize, at(0x90))
        .dword((EXPORT_OFFSET + 0x54) as usize, at(0x98))
        .word((EXPORT_OFFSET + 0x60) as usize, 0)
        .word((EXPORT_OFFSET + 0x62) as usize, 2)
        .text((EXPORT_OFFSET + 0x80) as usize, "test.dll")
        .text((EXPORT_OFFSET + 0x90) as usize, "Alpha")
        .text((EXPORT_OFFSET + 0x98) as usize, "Beta")
        .text((EXPORT_OFFSET + 0xa0) as usize, "other.Target");
}

fn write_tls(tables: &mut Blob, rdata: u32) {
    let offset = TLS_OFFSET as usize;
    tables
        .dword(offset, IMAGE_BASE + DATA_RVA)
        .dword(offset + 4, IMAGE_BASE + DATA_RVA + 0x10)
        .dword(offset + 8, IMAGE_BASE + DATA_RVA + 0x10)
        .dword(offset + 12, IMAGE_BASE + rdata + CALLBACKS_OFFSET)
        .dword(offset + 16, 0x20)
        .dword(CALLBACKS_OFFSET as usize, CALLBACK_ONE)
        .dword(CALLBACKS_OFFSET as usize + 4, CALLBACK_TWO);
}

fn write_load_configuration(tables: &mut Blob, rdata: u32, options: SampleOptions) {
    let offset = LOAD_CONFIGURATION_OFFSET as usize;
    tables
        .dword(offset, options.load_configuration_size)
        .dword(offset + 4, 0x43e8_b9d4)
        .word(offset + 8, 1)
        .word(offset + 10, 2)
        .dword(offset + 60, IMAGE_BASE + DATA_RVA + 4)
        .dword(offset + 64, IMAGE_BASE + rdata + SEH_TABLE_OFFSET)
        .dword(offset + 68, options.safe_handler_count)
        .dword(SEH_TABLE_OFFSET as usize, TEXT_RVA + 0x300)
        .dword(SEH_TABLE_OFFSET as usize + 4, TEXT_RVA + 0x340);
}
