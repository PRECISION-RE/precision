use std::fmt;

/// Whether, and as what, an operation is exposed through MCP; the Rust form of the `McpExposure` enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum McpExposure {
    /// Not declared.
    Unspecified,
    /// Not exposed.
    None,
    /// Exposed as a tool.
    Tool,
    /// Exposed as a resource.
    Resource,
}

impl McpExposure {
    /// The exposure named by the enum value `name`, `None` for a name the registry options do not define.
    #[must_use]
    pub fn from_value_name(name: &str) -> Option<Self> {
        Some(match name {
            "MCP_EXPOSURE_UNSPECIFIED" => Self::Unspecified,
            "MCP_EXPOSURE_NONE" => Self::None,
            "MCP_EXPOSURE_TOOL" => Self::Tool,
            "MCP_EXPOSURE_RESOURCE" => Self::Resource,
            _ => return Option::None,
        })
    }

    /// Kebab-case name of the exposure.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unspecified => "unspecified",
            Self::None => "none",
            Self::Tool => "tool",
            Self::Resource => "resource",
        }
    }
}

impl fmt::Display for McpExposure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
