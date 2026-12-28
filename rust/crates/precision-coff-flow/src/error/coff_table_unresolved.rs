use object::SectionIndex;

/// Why a dispatch destination does not yield a table segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CoffTableUnresolved {
    /// Neither the destination nor the target symbol value is an absolute address field of the section.
    #[error("no absolute address field at the destination or the target symbol")]
    NoFieldAtDestination,
    /// A label boundary does not fall on a whole number of entries from the run.
    #[error("a table boundary is not aligned to whole entries")]
    MisalignedBoundary,
    /// The section holding the table has no original backing bytes.
    #[error("the section holding the table has no original backing")]
    UnbackedSection,
    /// A section the evaluation reads has a nonzero header address, which the section-offset model refuses.
    #[error("section {section:?} the table reads has the nonzero address {address:#x}")]
    NonzeroSectionAddress {
        /// Original one-based section whose header holds the address.
        section: SectionIndex,
        /// Original header virtual address.
        address: u32,
    },
    /// A table outside an executable section ends without a label or an index range that bounds it.
    #[error("a table outside executable code has no label or index range bound")]
    UnboundedDataTable,
}
