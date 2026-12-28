use std::fmt;

/// The kind of value whose length a request must bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BoundedKind {
    /// A string.
    String,
    /// Bytes.
    Bytes,
}

impl BoundedKind {
    /// The family of validation rules written for the kind.
    #[must_use]
    pub const fn group(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Bytes => "bytes",
        }
    }

    /// The rules of the family that bound the length of a value of the kind.
    #[must_use]
    pub const fn bounding_rules(self) -> &'static [&'static str] {
        match self {
            Self::String => &["max_len", "len", "max_bytes", "len_bytes", "const", "in"],
            Self::Bytes => &["max_len", "len", "const", "in"],
        }
    }
}

impl fmt::Display for BoundedKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.group())
    }
}
