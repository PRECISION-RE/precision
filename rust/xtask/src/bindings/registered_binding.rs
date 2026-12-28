use serde::Deserialize;

use super::binding_kind::BindingKind;

/// Crate on the bindings register, with the workspace members allowed to depend on it directly.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisteredBinding {
    /// Name of the binding crate.
    #[serde(rename = "crate")]
    pub crate_name: String,
    /// Why the crate is registered.
    pub kind: BindingKind,
    /// What the crate binds and why no pure-Rust path replaces it.
    pub reason: String,
    /// Replacement planned in the long term, required for a binding user.
    #[serde(default)]
    pub replacement: Option<String>,
    /// Workspace members allowed to declare the crate as a direct dependency.
    #[serde(default)]
    pub dependents: Vec<String>,
}

impl RegisteredBinding {
    /// Whether `member` may declare the crate as a direct dependency.
    #[must_use]
    pub fn allows(&self, member: &str) -> bool {
        self.dependents.iter().any(|dependent| dependent == member)
    }
}
