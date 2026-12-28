use object::SectionIndex;

use crate::CoffByteClassRange;

/// The class runs of one whole executable section, covering each of its bytes exactly once, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoffSectionClasses {
    /// Original one-based section index.
    pub section: SectionIndex,
    /// Contiguous class runs from offset zero to the end of the section.
    pub classes: Vec<CoffByteClassRange>,
}
