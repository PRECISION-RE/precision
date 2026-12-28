use std::fmt;

/// A part of an image a loader reads, named by the errors it raises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImagePart {
    /// The headers that open the file.
    Headers,
    /// The table of sections.
    SectionTable,
    /// The import table.
    Imports,
    /// The export table.
    Exports,
    /// The base relocations.
    Relocations,
    /// The thread local storage directory and its callbacks.
    Tls,
    /// The load configuration directory.
    LoadConfiguration,
    /// The table of safe exception handlers.
    SafeSehTable,
}

impl ImagePart {
    /// Name of the part.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Headers => "headers",
            Self::SectionTable => "section table",
            Self::Imports => "import table",
            Self::Exports => "export table",
            Self::Relocations => "base relocations",
            Self::Tls => "thread local storage directory",
            Self::LoadConfiguration => "load configuration",
            Self::SafeSehTable => "safe exception handler table",
        }
    }
}

impl fmt::Display for ImagePart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
