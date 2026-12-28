//! The loader interface and the model of a loaded image.
//!
//! A loader reads the bytes of an input and returns the image they describe: its sections with their address
//! ranges and permissions, the mapping between the file and the runtime image, its imports, exports, relocations,
//! TLS callbacks and load configuration with its table of safe exception handlers. A loader never panics on
//! malformed input: every failure is a typed error, and every count or size read from the input is checked against
//! a named resource bound before anything is allocated for it.

#![forbid(unsafe_code)]

mod configuration;
mod exports;
mod image;
mod imports;
mod reading;
mod relocations;
mod sections;
#[cfg(test)]
mod testing;
mod tls;

pub use configuration::{
    LoadConfiguration, LoadConfigurationField, LoadConfigurationValue, SafeSehTable,
};
pub use exports::{ExportTable, ExportTarget, ExportedSymbol};
pub use image::{LoadedImage, Machine};
pub use imports::{ImportKind, ImportedModule, ImportedSymbol};
pub use reading::{
    HostedInput, HostedLoadError, ImagePart, LOAD_PASS_NAME, LoadError, Loader, LoaderBudget,
};
pub use relocations::{Relocation, RelocationKind};
pub use sections::{Section, SectionName, SectionPermissions};
pub use tls::TlsDirectory;
