use std::fmt;

/// What an operation does to the project; the Rust form of the `EffectClass` enum of the registry options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EffectClass {
    /// Not declared.
    Unspecified,
    /// Reads the project and changes nothing.
    Read,
    /// Records an attributed, undoable change.
    Write,
    /// Undoes or redoes recorded changes.
    Revert,
    /// Writes to the version control of the project.
    Version,
    /// Controls a running operation without changing the project.
    Control,
    /// Discards stored state of the project that no journal entry undoes.
    Discard,
}

impl EffectClass {
    /// The class named by the enum value `name`, `None` for a name the registry options do not define.
    #[must_use]
    pub fn from_value_name(name: &str) -> Option<Self> {
        Some(match name {
            "EFFECT_CLASS_UNSPECIFIED" => Self::Unspecified,
            "EFFECT_CLASS_READ" => Self::Read,
            "EFFECT_CLASS_WRITE" => Self::Write,
            "EFFECT_CLASS_REVERT" => Self::Revert,
            "EFFECT_CLASS_VERSION" => Self::Version,
            "EFFECT_CLASS_CONTROL" => Self::Control,
            "EFFECT_CLASS_DISCARD" => Self::Discard,
            _ => return None,
        })
    }

    /// Kebab-case name of the class, as the surfaces show it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unspecified => "unspecified",
            Self::Read => "read",
            Self::Write => "write",
            Self::Revert => "revert",
            Self::Version => "version",
            Self::Control => "control",
            Self::Discard => "discard",
        }
    }
}

impl fmt::Display for EffectClass {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
