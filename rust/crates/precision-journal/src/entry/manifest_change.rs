use precision_project_format::{ManifestError, ProjectManifest};
use serde::{Deserialize, Serialize};

use crate::digest::ContentDigest;

/// The change of the project manifest by one entry: its complete content before and its complete content after.
///
/// Both images are complete, so replaying the change is idempotent and undoing it needs nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestChange {
    before: ProjectManifest,
    after: ProjectManifest,
}

impl ManifestChange {
    /// The change from the manifest `before` to the manifest `after`.
    #[must_use]
    pub const fn between(before: ProjectManifest, after: ProjectManifest) -> Self {
        Self { before, after }
    }

    /// The manifest before the change.
    #[must_use]
    pub const fn before(&self) -> &ProjectManifest {
        &self.before
    }

    /// The manifest after the change.
    #[must_use]
    pub const fn after(&self) -> &ProjectManifest {
        &self.after
    }

    /// Digest of the bytes of the manifest file before the change, the pre-image the change expects.
    ///
    /// # Errors
    ///
    /// [`ManifestError`] when the image cannot be written.
    pub fn before_digest(&self) -> Result<ContentDigest, ManifestError> {
        Ok(ContentDigest::of(&self.before.to_bytes()?))
    }

    /// Digest of the bytes of the manifest file after the change.
    ///
    /// # Errors
    ///
    /// [`ManifestError`] when the image cannot be written.
    pub fn after_digest(&self) -> Result<ContentDigest, ManifestError> {
        Ok(ContentDigest::of(&self.after.to_bytes()?))
    }
}
