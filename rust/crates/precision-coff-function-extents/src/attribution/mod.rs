mod associations;
mod coff_function_extents;
mod exit_evidence;
pub(crate) mod incoming_references;
mod mutable_tables;
mod owner_walk;
mod partitioned;
mod qualify_extents;
mod root_proof;
mod section_geometry;
mod section_roots;
mod sole_root;
mod spanned_root;
pub(crate) mod walk_causes;

pub use coff_function_extents::CoffFunctionExtents;
pub use qualify_extents::qualify_function_extents;
