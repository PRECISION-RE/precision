mod coff_comdat_graph;
mod coff_comdat_section;
mod error;
mod qualification;

pub use coff_comdat_graph::CoffComdatGraph;
pub use coff_comdat_section::CoffComdatSection;
pub use error::{CoffComdatError, CoffComdatIssue};
pub use qualification::qualify_comdat;
