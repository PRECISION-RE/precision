/// Name prefix of the `CodeView` debug sections, whose bytes never hold code addresses of a function.
pub(crate) const DEBUG_SECTION_PREFIX: &[u8] = b".debug$";

/// Address-bearing relocation types whose fields name a code location in another section.
pub(crate) const ADDRESS_REFERENCE_TYPES: [object::pe::RelocationType; 2] = [
    object::pe::IMAGE_REL_I386_DIR32,
    object::pe::IMAGE_REL_I386_DIR32NB,
];

/// The zero byte, which alignment fills a gap with.
pub(crate) const ZERO_BYTE: u8 = 0;
