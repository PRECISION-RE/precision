use std::io;
use std::path::PathBuf;

use thiserror::Error;

/// Failure reading the bindings register or the workspace dependencies it is checked against.
#[derive(Debug, Error)]
pub enum BindingsRegisterError {
    /// The register file could not be read.
    #[error("could not read the bindings register {}", path.display())]
    Read {
        /// File that was read.
        path: PathBuf,
        /// Operating-system error.
        #[source]
        source: io::Error,
    },
    /// The register file is not valid TOML of the expected shape.
    #[error("the bindings register {} is malformed", path.display())]
    Malformed {
        /// File that was parsed.
        path: PathBuf,
        /// Parse error.
        #[source]
        source: toml::de::Error,
    },
    /// A crate is registered twice.
    #[error("the crate {crate_name} is registered twice")]
    DuplicateEntry {
        /// Crate registered more than once.
        crate_name: String,
    },
    /// An entry gives no reason.
    #[error("the entry for {crate_name} gives no reason")]
    EmptyReason {
        /// Crate whose entry has no reason.
        crate_name: String,
    },
    /// A binding user has no long-term replacement.
    #[error("the binding user {crate_name} names no long-term replacement")]
    MissingReplacement {
        /// Crate whose entry has no replacement.
        crate_name: String,
    },
    /// The workspace metadata could not be read.
    #[error("the workspace metadata could not be read")]
    Metadata(#[from] cargo_metadata::Error),
}
