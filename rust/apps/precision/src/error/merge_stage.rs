use std::fmt;

use precision_project_format::MergeSide;

/// The step of a merge of the project tree that the merge driver refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MergeStage {
    /// The common ancestor version.
    Base,
    /// Our version, the one the merge result replaces.
    Ours,
    /// Their version.
    Theirs,
    /// An indexed actual parent of a multi-parent merge.
    Parent { index: usize },
    /// The committed version compared with the historical merge result.
    Committed,
    /// The claim-level merge of the three versions.
    Merge,
    /// The write of the merge result over our version.
    Result,
}

impl From<MergeSide> for MergeStage {
    fn from(side: MergeSide) -> Self {
        match side {
            MergeSide::Base => Self::Base,
            MergeSide::Ours => Self::Ours,
            MergeSide::Theirs => Self::Theirs,
            MergeSide::Parent { index } => Self::Parent { index },
            MergeSide::Committed => Self::Committed,
        }
    }
}

impl fmt::Display for MergeStage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Base => formatter.write_str("base version"),
            Self::Ours => formatter.write_str("our version"),
            Self::Theirs => formatter.write_str("their version"),
            Self::Merge => formatter.write_str("claim merge"),
            Self::Result => formatter.write_str("merge result"),
            Self::Parent { index } => write!(formatter, "parent {index} version"),
            Self::Committed => formatter.write_str("committed version"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MergeStage;
    use precision_project_format::MergeSide;

    #[test]
    fn each_input_version_keeps_its_identity_in_driver_diagnostics() {
        for (side, expected) in [
            (MergeSide::Base, "base version"),
            (MergeSide::Ours, "our version"),
            (MergeSide::Theirs, "their version"),
            (MergeSide::Parent { index: 2 }, "parent 2 version"),
            (MergeSide::Committed, "committed version"),
        ] {
            assert_eq!(MergeStage::from(side).to_string(), expected);
        }
    }
}
