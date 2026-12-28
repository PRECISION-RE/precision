use bon::Builder;
use precision_claims::{Claim, Element};
use precision_project_format::{EntityFile, EntityFileError, MergeRecord};
use serde::{Deserialize, Serialize};

use crate::digest::ContentDigest;

/// The change of one entity file by one entry: its complete content before and its complete content after.
///
/// Both images are complete, so replaying the change is idempotent and undoing it needs nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntityChange {
    element: Element,
    before: Vec<Claim>,
    after: Vec<Claim>,
    #[builder(default)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    before_records: Vec<MergeRecord>,
    #[builder(default)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    after_records: Vec<MergeRecord>,
}

impl EntityChange {
    /// Complete retained claim evidence from both images without copying it.
    pub(crate) fn claim_evidence(&self) -> impl Iterator<Item = &Claim> {
        self.before.iter().chain(&self.after)
    }

    /// The change from the file `before` to the file `after`, both about the same element.
    #[must_use]
    pub fn between(before: &EntityFile, after: &EntityFile) -> Self {
        Self {
            element: after.element(),
            before: before.claims().to_vec(),
            after: after.claims().to_vec(),
            before_records: before.records().to_vec(),
            after_records: after.records().to_vec(),
        }
    }

    /// Element whose file changes.
    #[must_use]
    pub const fn element(&self) -> Element {
        self.element
    }

    /// The file before the change; empty when the file did not exist.
    ///
    /// # Errors
    ///
    /// [`EntityFileError`] for foreign claims, foreign record subjects or invalid evidence.
    pub fn before_file(&self) -> Result<EntityFile, EntityFileError> {
        EntityFile::builder()
            .element(self.element)
            .claims(self.before.iter().cloned())
            .records(self.before_records.clone())
            .build()
    }

    /// The file after the change; empty when the file ceases to exist.
    ///
    /// # Errors
    ///
    /// [`EntityFileError`] for foreign claims, foreign record subjects or invalid evidence.
    pub fn after_file(&self) -> Result<EntityFile, EntityFileError> {
        EntityFile::builder()
            .element(self.element)
            .claims(self.after.iter().cloned())
            .records(self.after_records.clone())
            .build()
    }

    /// Digest of the bytes of the file before the change, the pre-image the change expects.
    ///
    /// # Errors
    ///
    /// [`EntityFileError`] when the image cannot be written.
    pub fn before_digest(&self) -> Result<ContentDigest, EntityFileError> {
        Ok(ContentDigest::of(&self.before_file()?.to_bytes()?))
    }

    /// Digest of the bytes of the file after the change.
    ///
    /// # Errors
    ///
    /// [`EntityFileError`] when the image cannot be written.
    pub fn after_digest(&self) -> Result<ContentDigest, EntityFileError> {
        Ok(ContentDigest::of(&self.after_file()?.to_bytes()?))
    }
}
