use std::fmt;

use serde::Deserialize;

/// Reason a crate is on the bindings register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BindingKind {
    /// Declarations of an operating-system interface, linked to an existing system library.
    OperatingSystemInterface,
    /// Third-party crate that binds such an interface for the workspace; tolerated as a last
    /// resort and flagged for long-term replacement.
    BindingUser,
}

impl BindingKind {
    /// Kebab-case name of the kind, as written in the register.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::OperatingSystemInterface => "operating-system-interface",
            Self::BindingUser => "binding-user",
        }
    }
}

impl fmt::Display for BindingKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
