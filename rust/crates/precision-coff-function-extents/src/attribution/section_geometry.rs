/// Geometry of the section that a partition covers.
pub(super) struct SectionGeometry {
    /// Original one-based section that holds the roots.
    pub(super) section: object::SectionIndex,
    /// File offset of the section's raw bytes.
    pub(super) raw_start: u64,
    /// Byte length of the section's raw bytes.
    pub(super) size: u64,
}
