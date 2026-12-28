use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use precision_claims::{
    ConflictAcknowledgement, ConflictId, ConflictResolutionAction, EvidenceDigest,
    ExaminedNamespaceEntry, ExaminedNamespaceReference, NamespaceId,
};
use precision_project_format::{
    EvidenceFileError, EvidencePath, EvidenceRoot, TreeImport, decode_evidence_chunk,
    decode_evidence_root, namespace_evidence_digest,
};
use precision_resource_bounds::ResourceBounds;

use super::ReviewEvidenceIssue;

type CheckedEvidence<T> = Result<T, Arc<EvidenceFileError>>;
type EvidenceIdentities = BTreeSet<(NamespaceId, EvidenceDigest)>;

/// Each file is decoded at most once in one import. Retain the identities, never a second copy of the witnesses.
#[derive(Default)]
struct ReviewEvidence {
    roots: BTreeMap<EvidencePath, CheckedEvidence<EvidenceRoot>>,
    chunks: BTreeMap<EvidencePath, CheckedEvidence<EvidenceIdentities>>,
}

impl ReviewEvidenceIssue {
    pub(crate) fn collect(import: &TreeImport, bounds: &ResourceBounds) -> Vec<Self> {
        let mut checked = ReviewEvidence::default();
        let mut issues = Vec::new();
        for (&conflict, file) in import.conflicts() {
            for (index, acknowledgement) in file.acknowledgements().iter().enumerate() {
                let mut seen = BTreeSet::new();
                for reference in references(acknowledgement) {
                    if seen.insert((reference.address, reference.namespace, reference.digest))
                        && let Some(issue) =
                            checked.inspect(import, bounds, conflict, index + 1, reference)
                    {
                        issues.push(issue);
                    }
                }
            }
        }
        issues
    }
}

/// A later review may include an earlier human decision even when it has no native analysis of its own.
fn references(
    review: &ConflictAcknowledgement,
) -> impl Iterator<Item = &ExaminedNamespaceReference> {
    let actions = match review.resolution() {
        Some(ConflictResolutionAction::Claims { claims }) => claims.as_slice(),
        _ => &[],
    };
    let decisions = review
        .claims()
        .iter()
        .chain(actions)
        .filter_map(|claim| claim.content().decision()?.analysis());
    review
        .analysis()
        .into_iter()
        .chain(decisions)
        .flat_map(|analysis| &analysis.namespaces)
        .filter_map(|entry| match entry {
            ExaminedNamespaceEntry::Referenced(reference) => Some(reference),
            ExaminedNamespaceEntry::Inline(_) => None,
        })
}

impl ReviewEvidence {
    fn inspect(
        &mut self,
        import: &TreeImport,
        bounds: &ResourceBounds,
        conflict: ConflictId,
        line: usize,
        reference: &ExaminedNamespaceReference,
    ) -> Option<ReviewEvidenceIssue> {
        let path = EvidencePath::for_address(reference.address);
        let files = import.evidence();
        let Some(bytes) = files.get(&path) else {
            return Some(ReviewEvidenceIssue::Unavailable {
                conflict,
                line,
                path,
            });
        };
        let root = self.roots.entry(path).or_insert_with(|| {
            decode_evidence_root(reference.address, bytes, bounds).map_err(Arc::new)
        });
        let root = match root {
            Ok(root) => root,
            Err(source) => {
                return Some(ReviewEvidenceIssue::Root {
                    conflict,
                    line,
                    path,
                    source: Arc::clone(source).into(),
                });
            }
        };
        let mut matched = false;
        for &chunk in root.chunks() {
            let path = EvidencePath::for_address(chunk);
            let Some(bytes) = files.get(&path) else {
                return Some(ReviewEvidenceIssue::Unavailable {
                    conflict,
                    line,
                    path,
                });
            };
            let records = self
                .chunks
                .entry(path)
                .or_insert_with(|| chunk_identities(path, bytes, bounds).map_err(Arc::new));
            match records {
                Ok(records) => {
                    matched |= records.contains(&(reference.namespace, reference.digest));
                }
                Err(source) => {
                    return Some(ReviewEvidenceIssue::Chunk {
                        conflict,
                        line,
                        path,
                        source: Arc::clone(source).into(),
                    });
                }
            }
        }
        (!matched).then_some(ReviewEvidenceIssue::Mismatch {
            conflict,
            line,
            path,
            namespace: reference.namespace,
            digest: reference.digest,
        })
    }
}

fn chunk_identities(
    path: EvidencePath,
    bytes: &[u8],
    bounds: &ResourceBounds,
) -> Result<EvidenceIdentities, EvidenceFileError> {
    let address = path.address();
    decode_evidence_chunk(address, bytes, bounds)?
        .into_iter()
        .enumerate()
        .map(|(index, record)| {
            let digest =
                namespace_evidence_digest(&record).map_err(|source| EvidenceFileError::Record {
                    address,
                    line: index + 1,
                    source,
                })?;
            Ok((record.namespace, digest))
        })
        .collect()
}
