use std::fmt;

/// Who wrote what a text field holds; the Rust form of the `TextOrigin` enum of the registry options.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextOrigin {
    /// Not declared.
    Unspecified,
    /// The product: its words, identifiers, digests, tokens and numbers.
    Product,
    /// The analysed program.
    Program,
    /// A record of a user, an agent or a producer, which may copy the program.
    Record,
    /// A composition of the product around values it did not write.
    Mixed,
}

impl TextOrigin {
    /// Every origin, in declaration order.
    pub const ALL: [Self; 5] = [
        Self::Unspecified,
        Self::Product,
        Self::Program,
        Self::Record,
        Self::Mixed,
    ];

    /// The origin named by the enum value `name`, `None` for a name the registry options do not define.
    #[must_use]
    pub fn from_value_name(name: &str) -> Option<Self> {
        Some(match name {
            "TEXT_ORIGIN_UNSPECIFIED" => Self::Unspecified,
            "TEXT_ORIGIN_PRODUCT" => Self::Product,
            "TEXT_ORIGIN_PROGRAM" => Self::Program,
            "TEXT_ORIGIN_RECORD" => Self::Record,
            "TEXT_ORIGIN_MIXED" => Self::Mixed,
            _ => return None,
        })
    }

    /// Kebab-case name of the origin, as the JSON Schema of a field shows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unspecified => "unspecified",
            Self::Product => "product",
            Self::Program => "program",
            Self::Record => "record",
            Self::Mixed => "mixed",
        }
    }

    /// The origin whose [`name`](Self::name) is `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|origin| origin.name() == name)
    }

    /// Whether a reader treats the text as data: the product did not write all of it.
    #[must_use]
    pub const fn is_data(self) -> bool {
        match self {
            Self::Program | Self::Record | Self::Mixed => true,
            Self::Unspecified | Self::Product => false,
        }
    }
}

impl fmt::Display for TextOrigin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
