use bon::Builder;

use crate::{CommitSignature, PrecisionTrailers, RevisionId};

/// Exact commit graph, tree, signatures and evaluation assertions used for historical analysis.
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct CommitMetadata {
    id: RevisionId,
    tree: RevisionId,
    parents: Vec<RevisionId>,
    author: CommitSignature,
    committer: CommitSignature,
    trailers: PrecisionTrailers,
}

impl CommitMetadata {
    /// Complete commit identity.
    #[must_use]
    pub const fn id(&self) -> &RevisionId {
        &self.id
    }

    /// Complete root tree identity.
    #[must_use]
    pub const fn tree(&self) -> &RevisionId {
        &self.tree
    }

    /// Original parent order, including every octopus parent.
    #[must_use]
    pub fn parents(&self) -> &[RevisionId] {
        &self.parents
    }

    /// Original author identity, time and timezone.
    #[must_use]
    pub const fn author(&self) -> &CommitSignature {
        &self.author
    }

    /// Original committer identity, time and timezone.
    #[must_use]
    pub const fn committer(&self) -> &CommitSignature {
        &self.committer
    }

    /// Checked assertions from the final message paragraph.
    #[must_use]
    pub const fn trailers(&self) -> &PrecisionTrailers {
        &self.trailers
    }

    /// Whether exactly one parent matches the asserted fully evaluated revision.
    #[must_use]
    pub fn is_evaluation_boundary(&self) -> bool {
        matches!(self.parents.as_slice(), [parent] if self.trailers.evaluated_revision() == Some(parent))
    }
}

#[cfg(test)]
mod tests {
    use super::CommitMetadata;
    use crate::{CommitIdentity, CommitSignature, CommitTime, PrecisionTrailers, RevisionId};

    #[test]
    fn evaluation_boundaries_require_exactly_the_asserted_full_parent() {
        let signature = CommitSignature::builder()
            .identity(CommitIdentity::new("Author", "author@example.test").unwrap())
            .time(
                CommitTime::builder()
                    .seconds_since_unix_epoch(0)
                    .offset_seconds(0)
                    .build(),
            )
            .build();
        for width in [40, 64] {
            let first = RevisionId::new("a".repeat(width)).unwrap();
            let second = RevisionId::new("b".repeat(width)).unwrap();
            for (parents, evaluated, boundary) in [
                (vec![], Some(&first), false),
                (vec![first.clone()], None, false),
                (vec![first.clone()], Some(&first), true),
                (vec![first.clone()], Some(&second), false),
                (vec![first.clone(), second.clone()], Some(&first), false),
                (vec![second.clone(), first.clone()], Some(&first), false),
            ] {
                let trailers = PrecisionTrailers::of_message(&evaluated.map_or_else(
                    || "message\n\nPrecision-Format: 0.0.3".to_owned(),
                    |revision| format!("message\n\nPrecision-Evaluated: {revision}"),
                ))
                .unwrap();
                let metadata = CommitMetadata::builder()
                    .id(second.clone())
                    .tree(first.clone())
                    .parents(parents.clone())
                    .author(signature.clone())
                    .committer(signature.clone())
                    .trailers(trailers.clone())
                    .build();
                assert_eq!(metadata.parents(), parents);
                assert_eq!(metadata.id(), &second);
                assert_eq!(metadata.tree(), &first);
                assert_eq!(metadata.author(), &signature);
                assert_eq!(metadata.committer(), &signature);
                assert_eq!(metadata.trailers(), &trailers);
                assert_eq!(metadata.is_evaluation_boundary(), boundary);
            }
        }
    }
}
