use std::fmt;
use std::path::PathBuf;

use precision_contract_projection::CompatibilityReport;

/// Outcome of the comparison of the contract sources with the baseline of the last released contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompatibilityVerdict {
    /// No baseline exists yet: nothing was compared.
    NoBaseline {
        /// File where the baseline is expected.
        path: PathBuf,
        /// Whether the run demanded a baseline, which makes the missing one a failure.
        required: bool,
    },
    /// The contract was compared with the baseline.
    Compared {
        /// Every incompatibility found.
        report: CompatibilityReport,
    },
}

impl CompatibilityVerdict {
    /// Whether the gate passed.
    #[must_use]
    pub fn passed(&self) -> bool {
        match self {
            Self::NoBaseline { required, .. } => !required,
            Self::Compared { report } => report.is_compatible(),
        }
    }
}

impl fmt::Display for CompatibilityVerdict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoBaseline { path, required } => {
                writeln!(
                    formatter,
                    "contract-compatibility: no baseline at {}",
                    path.display()
                )?;
                if *required {
                    writeln!(formatter, "a baseline is required: FAILED")
                } else {
                    writeln!(
                        formatter,
                        "nothing was compared; the release of the first contract version writes it with contract-baseline"
                    )
                }
            }
            Self::Compared { report } if report.is_compatible() => {
                writeln!(
                    formatter,
                    "contract-compatibility: the contract is compatible with the baseline"
                )
            }
            Self::Compared { report } => {
                writeln!(
                    formatter,
                    "contract-compatibility: {} incompatibilities with the baseline",
                    report.incompatibilities().len()
                )?;
                write!(formatter, "{report}")
            }
        }
    }
}
