/// One relocation record of a fixture section.
#[derive(Debug, Clone, Copy)]
pub struct FixtureRelocation {
    /// Section offset of the relocated field.
    pub offset: u32,
    /// Raw i386 relocation type.
    pub typ: u16,
    /// Primary symbol index of the target, counting auxiliary records.
    pub symbol: u32,
}
