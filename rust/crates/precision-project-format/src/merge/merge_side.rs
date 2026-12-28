use std::fmt;

/// An ancestor, actual parent or committed version read by a merge or historical evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MergeSide {
    /// The common ancestor.
    Base,
    /// Our version.
    Ours,
    /// Their version.
    Theirs,
    /// Actual parent in the supplied order of an all-parent merge.
    Parent {
        /// Zero-based parent position.
        #[serde(with = "precision_decimal_integer::decimal_string")]
        index: usize,
    },
    /// The committed result compared with historical recomputation.
    Committed,
}

impl fmt::Display for MergeSide {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Base => formatter.write_str("base"),
            Self::Ours => formatter.write_str("ours"),
            Self::Theirs => formatter.write_str("theirs"),
            Self::Parent { index } => write!(formatter, "parent {index}"),
            Self::Committed => formatter.write_str("committed"),
        }
    }
}
