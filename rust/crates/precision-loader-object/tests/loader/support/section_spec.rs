/// A section of a synthetic image: where it loads, how large it is in memory, what it allows and what its data is.
#[derive(Debug, Clone)]
pub(crate) struct SectionSpec {
    pub(crate) name: &'static str,
    pub(crate) rva: u32,
    pub(crate) virtual_size: u32,
    pub(crate) characteristics: u32,
    pub(crate) data: Vec<u8>,
}

/// Characteristics of a section that holds code: code, read and execute.
pub(crate) const CODE: u32 = object::pe::IMAGE_SCN_CNT_CODE.0
    | object::pe::IMAGE_SCN_MEM_EXECUTE.0
    | object::pe::IMAGE_SCN_MEM_READ.0;

/// Characteristics of a section that holds read-only data.
pub(crate) const READ_ONLY_DATA: u32 = 0x4000_0040;

/// Characteristics of a section that holds data written at run time.
pub(crate) const READ_WRITE_DATA: u32 = 0xC000_0040;
