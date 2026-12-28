use serde::Deserialize;

/// Persisted identity fields awaiting the commit identity validator.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CommitIdentityWire {
    pub(super) name: String,
    pub(super) email: String,
}
