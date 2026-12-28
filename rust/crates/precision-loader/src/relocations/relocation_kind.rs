/// What the loader does at a relocation when the image is not loaded at its preferred base.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelocationKind {
    /// Adds the high 16 bits of the difference to the 16-bit field.
    High,
    /// Adds the low 16 bits of the difference to the 16-bit field.
    Low,
    /// Adds the difference to the 32-bit field.
    HighLow,
    /// Adds the difference to the 64-bit field.
    Dir64,
    /// A kind this model does not interpret, by its number in the relocation table.
    Other(u8),
}
