use std::fmt;

/// Why a checkpoint is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CheckpointReason {
    /// The attribution tuple changed, which closes the run of entries before it.
    AttributionChanged,
    /// Nothing changed for the idle interval.
    Idle,
    /// The user asked to save.
    ExplicitSave,
    /// The session ends.
    SessionClose,
    /// A version-control operation is about to run and needs the work committed.
    BeforeVersionControlOperation,
}

impl CheckpointReason {
    /// Kebab-case name of the reason, written in the summary of the commit.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::AttributionChanged => "attribution-changed",
            Self::Idle => "idle",
            Self::ExplicitSave => "explicit-save",
            Self::SessionClose => "session-close",
            Self::BeforeVersionControlOperation => "before-version-control-operation",
        }
    }
}

impl fmt::Display for CheckpointReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
