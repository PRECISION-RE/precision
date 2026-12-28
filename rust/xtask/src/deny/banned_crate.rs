use serde::Deserialize;

/// Crate the policy bans, with the reason it is banned.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct BannedCrate {
    /// Name of the banned crate.
    #[serde(rename = "crate")]
    pub name: String,
    /// Why the crate is banned.
    pub reason: String,
}
