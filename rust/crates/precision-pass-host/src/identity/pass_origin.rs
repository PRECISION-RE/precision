use std::fmt;

/// Where the code of a pass comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PassOrigin {
    /// A pass shipped with the program.
    BuiltIn,
    /// A pass contributed by an extension.
    Extension,
}

impl PassOrigin {
    /// Lowercase name of the origin, as shown in messages.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::BuiltIn => "built-in",
            Self::Extension => "extension",
        }
    }
}

impl fmt::Display for PassOrigin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
