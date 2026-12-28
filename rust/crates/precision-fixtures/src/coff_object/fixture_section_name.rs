use object::pe::IMAGE_SIZEOF_SHORT_NAME;

/// Name of a fixture section, as its section header holds it.
#[derive(Debug, Clone)]
pub enum FixtureSectionName {
    /// Name held inline in the eight-byte header field, padded with zeros.
    Inline([u8; IMAGE_SIZEOF_SHORT_NAME]),
    /// Name held in the string table, which the header reaches through its decimal offset.
    StringTable(String),
}

impl From<[u8; IMAGE_SIZEOF_SHORT_NAME]> for FixtureSectionName {
    fn from(name: [u8; IMAGE_SIZEOF_SHORT_NAME]) -> Self {
        Self::Inline(name)
    }
}
