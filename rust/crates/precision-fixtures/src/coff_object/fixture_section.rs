use super::{FixtureRelocation, FixtureSectionName};

/// One section of a fixture object.
#[derive(Debug, Clone)]
pub struct FixtureSection {
    /// Section name, inline or through the string table.
    pub name: FixtureSectionName,
    /// Raw section characteristics.
    pub characteristics: u32,
    /// Section contents.
    pub bytes: Vec<u8>,
    /// Relocation records of the section, in table order.
    pub relocations: Vec<FixtureRelocation>,
}
