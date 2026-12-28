//! The loader interface implemented over the `object` crate.
//!
//! PE32 image loading with import, export, relocation, thread-local storage and load-configuration metadata.
//! Load-configuration fields are bounded by the declared directory size.
//! A field beyond that size is absent from the result.

#![forbid(unsafe_code)]

mod reproducibility;
pub use reproducibility::AttestedObjectLoader;

mod directories;
mod image;
mod object_loader;
mod reader;

pub use object_loader::ObjectLoader;
