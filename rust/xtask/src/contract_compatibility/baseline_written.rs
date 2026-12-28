use std::fmt;
use std::path::PathBuf;

/// The baseline the gate wrote from the contract sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaselineWritten {
    path: PathBuf,
    version: String,
    bytes: usize,
}

impl BaselineWritten {
    pub(super) const fn new(path: PathBuf, version: String, bytes: usize) -> Self {
        Self {
            path,
            version,
            bytes,
        }
    }

    /// File the baseline was written to.
    #[must_use]
    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    /// Version of the contract the baseline records.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Size of the baseline in bytes.
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.bytes
    }
}

impl fmt::Display for BaselineWritten {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            formatter,
            "contract-baseline: wrote {} bytes for the contract version {} to {}",
            self.bytes,
            self.version,
            self.path.display()
        )
    }
}
