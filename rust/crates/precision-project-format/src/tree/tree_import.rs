use std::collections::BTreeMap;

use crate::{ConflictFile, EvidencePath, MergeRecordId, MergeReviewFile};
use bon::Builder;
use precision_claims::{ConflictId, Element};

use super::rejected_file::RejectedFile;
use crate::entity::EntityFile;
use crate::manifest::ProjectManifest;

/// What reading the project tree gave: the manifest, imported entity/review records and per-file refusals.
#[derive(Debug, Builder)]
pub struct TreeImport {
    manifest: ProjectManifest,
    entities: BTreeMap<Element, EntityFile>,
    #[builder(default)]
    conflicts: BTreeMap<ConflictId, ConflictFile>,
    #[builder(default)]
    merge_reviews: BTreeMap<MergeRecordId, MergeReviewFile>,
    #[builder(default)]
    evidence: BTreeMap<EvidencePath, Vec<u8>>,
    rejected: Vec<RejectedFile>,
}

impl TreeImport {
    /// Evidence files that read, by path, each with bytes that hash to the address the path names.
    #[must_use]
    pub const fn evidence(&self) -> &BTreeMap<EvidencePath, Vec<u8>> {
        &self.evidence
    }

    /// Immutable merge reviews keyed by semantic merge record identity.
    #[must_use]
    pub const fn merge_reviews(&self) -> &BTreeMap<MergeRecordId, MergeReviewFile> {
        &self.merge_reviews
    }

    /// The manifest.
    #[must_use]
    pub const fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }

    /// The entity files that imported, by element.
    #[must_use]
    pub const fn entities(&self) -> &BTreeMap<Element, EntityFile> {
        &self.entities
    }

    /// Historical review files by conflict identity, independent of current claim files.
    #[must_use]
    pub const fn conflicts(&self) -> &BTreeMap<ConflictId, ConflictFile> {
        &self.conflicts
    }

    /// The files that did not import, sorted by path.
    #[must_use]
    pub fn rejected(&self) -> &[RejectedFile] {
        &self.rejected
    }

    /// Transfers complete per-file refusals after admitted content is consumed.
    #[must_use]
    pub fn into_rejected(self) -> Vec<RejectedFile> {
        self.rejected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RejectionReason;

    #[test]
    fn ownership_transfer_retains_each_refused_file() {
        let import = TreeImport::builder()
            .manifest(ProjectManifest::builder().build())
            .entities(BTreeMap::new())
            .rejected(vec![RejectedFile::new(
                "precision/invalid".into(),
                RejectionReason::NotARegularFile,
            )])
            .build();
        let files = import.into_rejected();
        let [file] = files.as_slice() else {
            panic!("the complete refusal must survive ownership transfer");
        };
        assert_eq!(file.path(), "precision/invalid");
        assert!(matches!(file.reason(), RejectionReason::NotARegularFile));
    }
}
