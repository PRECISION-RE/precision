use std::fmt;

/// Unit in which a bound and the value checked against it are expressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BoundUnit {
    /// Size or memory measured in bytes.
    Bytes,
    /// Number of entries, items or queued elements.
    Entries,
    /// Duration measured in milliseconds.
    Milliseconds,
    /// Number of nested levels on the active traversal path.
    Depth,
    /// Number of expression evaluation operations.
    Steps,
}

impl BoundUnit {
    /// Stable lowercase unit name used in messages and resource evidence.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bytes => "bytes",
            Self::Entries => "entries",
            Self::Milliseconds => "milliseconds",
            Self::Depth => "depth",
            Self::Steps => "steps",
        }
    }
}

impl fmt::Display for BoundUnit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::BoundUnit;

    #[test]
    fn each_unit_displays_its_plural_name() {
        assert_eq!(BoundUnit::Bytes.to_string(), "bytes");
        assert_eq!(BoundUnit::Entries.to_string(), "entries");
        assert_eq!(BoundUnit::Milliseconds.to_string(), "milliseconds");
        assert_eq!(BoundUnit::Depth.to_string(), "depth");
        assert_eq!(BoundUnit::Steps.to_string(), "steps");
    }
}
