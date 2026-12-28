mod coff_section;
mod coff_section_backing;
mod coff_section_span;
mod definition;
mod reading;
mod span;

pub use crate::error::CoffSectionRangeError;
pub use coff_section::CoffSection;
pub use coff_section_backing::CoffSectionBacking;
pub use coff_section_span::CoffSectionSpan;
pub use definition::CoffSectionDefinition;
