use precision_claims::ProducerVersion;
use precision_version_control::{CommitSignature, RevisionId};
use serde::{Deserialize, Serialize};

use crate::RecordError;
use crate::codec::canonical_set;

/// Original merge commit metadata and the version that evaluated its semantics.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeProvenance {
    merge: RevisionId,
    parents: Vec<RevisionId>,
    author: Option<CommitSignature>,
    committer: Option<CommitSignature>,
    recompute_version: ProducerVersion,
}

impl MergeProvenance {
    /// Exact original commit metadata with the supplied product evaluator version.
    #[must_use]
    pub fn for_commit(
        metadata: &precision_version_control::CommitMetadata,
        product_version: &ProducerVersion,
    ) -> Self {
        Self::builder()
            .merge(metadata.id().clone())
            .parents(metadata.parents().to_vec())
            .author(metadata.author().clone())
            .committer(metadata.committer().clone())
            .recompute_version(product_version.clone())
            .build()
    }

    /// Complete object name of the evaluated merge.
    #[must_use]
    pub const fn merge(&self) -> &RevisionId {
        &self.merge
    }

    /// Original parent order retained in the commit.
    #[must_use]
    pub fn parents(&self) -> &[RevisionId] {
        &self.parents
    }

    /// Original author, absent when no valid signature was available.
    #[must_use]
    pub const fn author(&self) -> Option<&CommitSignature> {
        self.author.as_ref()
    }

    /// Original committer, absent when no valid signature was available.
    #[must_use]
    pub const fn committer(&self) -> Option<&CommitSignature> {
        self.committer.as_ref()
    }

    /// Product version of the evaluator.
    #[must_use]
    pub const fn recompute_version(&self) -> &ProducerVersion {
        &self.recompute_version
    }

    /// Sorted canonical set union, preserving every distinct provenance payload.
    ///
    /// # Errors
    /// [`RecordError`] when an item cannot be canonically encoded.
    pub fn canonical_union(left: &[Self], right: &[Self]) -> Result<Vec<Self>, RecordError> {
        canonical_set(left.iter().chain(right).cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{decode_record, encode_record};
    use precision_version_control::{CommitIdentity, CommitTime};

    fn provenance(merge: char, version: &str) -> MergeProvenance {
        let signature = CommitSignature::builder()
            .identity(CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap())
            .time(
                CommitTime::builder()
                    .seconds_since_unix_epoch(i64::MAX)
                    .offset_seconds(19800)
                    .build(),
            )
            .build();
        MergeProvenance::builder()
            .merge(RevisionId::new(merge.to_string().repeat(40)).unwrap())
            .parents(vec![
                RevisionId::new("b".repeat(40)).unwrap(),
                RevisionId::new("a".repeat(40)).unwrap(),
            ])
            .author(signature.clone())
            .committer(signature)
            .recompute_version(ProducerVersion::new(version).unwrap())
            .build()
    }

    #[test]
    fn canonical_provenance_preserves_exact_metadata_and_parent_order() {
        let original = provenance('c', "0.0.21");
        let encoded = encode_record(&original).unwrap();
        let decoded: MergeProvenance = decode_record(&encoded).unwrap();
        assert_eq!(decoded, original);
        assert_eq!(encode_record(&decoded).unwrap(), encoded);
        assert_eq!(decoded.parents().first().unwrap().as_str(), "b".repeat(40));
        assert_eq!(decoded.merge(), original.merge());
        assert_eq!(decoded.author(), original.author());
        assert_eq!(decoded.committer(), original.committer());
        assert_eq!(decoded.recompute_version(), original.recompute_version());
        let json: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(
            json["author"]["time"]["seconds_since_unix_epoch"],
            i64::MAX.to_string()
        );
    }

    #[test]
    fn provenance_union_is_commutative_idempotent_and_keeps_distinct_versions() {
        let first = provenance('c', "0.0.21");
        let revised = provenance('c', "0.0.22");
        let other = provenance('d', "0.0.21");
        let left = [other.clone(), first.clone(), first.clone()];
        let right = [revised.clone(), other];
        let union = MergeProvenance::canonical_union(&left, &right).unwrap();
        assert_eq!(union.len(), 3);
        assert!(union.contains(&first));
        assert!(union.contains(&revised));
        assert_eq!(
            union,
            MergeProvenance::canonical_union(&right, &left).unwrap()
        );
        assert_eq!(
            union,
            MergeProvenance::canonical_union(&union, &union).unwrap()
        );
        let keys: Vec<_> = union
            .iter()
            .map(|item| encode_record(item).unwrap())
            .collect();
        assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
