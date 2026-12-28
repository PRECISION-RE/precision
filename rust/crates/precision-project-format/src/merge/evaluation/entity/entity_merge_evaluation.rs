use std::collections::{BTreeMap, BTreeSet};

use precision_claims::{Claim, ClaimId};
use precision_resource_bounds::ResourceBounds;

use super::ClaimMergeEvaluation;
use crate::merge::entity::EntityContentMerge;
use crate::merge::evaluation::comparison::MergeEvaluationRecords;
use crate::merge::evaluation::evidence::evaluated_records;
use crate::merge::file::{MergeVersionReader, MergeVersions};
use crate::{
    ClaimState, EntityFile, EntityPath, MergeError, MergeEvidence, MergeProvenance, MergeRecord,
    MergeSide,
};

/// Pure per-claim evaluation of a committed entity against all actual parents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityMergeEvaluation {
    recomputed: EntityFile,
    subjects: Vec<ClaimMergeEvaluation>,
}

impl EntityMergeEvaluation {
    /// Canonical persistent findings for every non-clean, non-deferred claim comparison.
    ///
    /// Original merge metadata and evaluator version remain outside semantic identities.
    ///
    /// # Errors
    ///
    /// Invalid evaluation/provenance, complete finding count and record-size refusals remain typed.
    pub fn findings(
        &self,
        provenance: &MergeProvenance,
        bounds: &ResourceBounds,
    ) -> Result<Vec<MergeRecord>, MergeError> {
        let evidence = self.subjects.iter().filter_map(|subject| {
            subject.finding_evidence().map(|comparison| {
                (
                    MergeEvidence::ClaimEvaluation {
                        element: self.recomputed.element(),
                        claim: subject.claim(),
                        base: subject.base(),
                        comparison: Box::new(comparison),
                    },
                    subject.parents().len(),
                )
            })
        });
        evaluated_records(evidence, provenance, bounds)
    }

    /// Parses bounded historical versions and evaluates every claim against the committed bytes.
    ///
    /// Empty entity bytes represent absence, including a committed sole-claim deletion.
    /// Actual parents retain their zero-based input positions in refusal diagnostics.
    ///
    /// # Errors
    ///
    /// Refused ancestor, parent or committed input retains its labelled typed cause.
    /// Canonical evidence failures and complete recomputed-output bounds remain typed.
    pub fn evaluate_bytes(
        path: &EntityPath,
        base: &[u8],
        first: &[u8],
        remaining: &[&[u8]],
        committed: &[u8],
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        let versions = MergeVersions::parents(base, first, remaining);
        let reader = MergeVersionReader::new(bounds);
        let base = reader.entity(path, MergeSide::Base, versions.base())?;
        let (first, remaining) =
            versions.read_parents(|side, bytes| reader.entity(path, side, bytes))?;
        let committed = reader.entity(path, MergeSide::Committed, committed)?;
        let remaining: Vec<_> = remaining.iter().collect();
        Self::evaluate(Some(&base), &first, &remaining, &committed, bounds)
    }

    /// Recomputes entity content and compares every historical claim on parsed values.
    ///
    /// Claims present only in the committed file remain visible as hand edits.
    /// An empty committed entity represents a removed file, including a sole-claim deletion.
    /// Exact regenerated record identity and unchanged kept state are both required for deferral.
    ///
    /// # Errors
    ///
    /// Distinct element identities, canonical evidence failures and complete output bounds remain typed.
    pub fn evaluate(
        base: Option<&EntityFile>,
        first: &EntityFile,
        remaining: &[&EntityFile],
        committed: &EntityFile,
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        if committed.element() != first.element() {
            return Err(MergeError::ElementMismatch);
        }
        let content = EntityContentMerge::merge(base, first, remaining, bounds)?;
        let records = MergeEvaluationRecords::new(&content.records, committed.records())?;
        let mut expected = BTreeMap::new();
        for (identity, evidence) in records.generated() {
            if let MergeEvidence::ClaimDeletion { claim, .. } = evidence {
                expected.insert(*claim, identity);
            }
        }
        let parents: Vec<_> = std::iter::once(first)
            .chain(remaining.iter().copied())
            .collect();
        let ids: BTreeSet<ClaimId> = base
            .into_iter()
            .chain(parents.iter().copied())
            .chain(std::iter::once(committed))
            .flat_map(|file| file.claims().iter().map(Claim::id))
            .collect();
        let subjects = ids
            .into_iter()
            .map(|id| {
                ClaimMergeEvaluation::new(
                    id,
                    ClaimState::of(base.and_then(|file| file.get(&id))),
                    parents
                        .iter()
                        .map(|file| ClaimState::of(file.get(&id)))
                        .collect(),
                    ClaimState::of(content.merged.get(&id)),
                    ClaimState::of(committed.get(&id)),
                    expected.get(&id).copied(),
                    &records,
                )
            })
            .collect();
        Ok(Self {
            recomputed: content.merged,
            subjects,
        })
    }

    /// Complete canonical result from the shared all-parent merge owner.
    #[must_use]
    pub const fn recomputed(&self) -> &EntityFile {
        &self.recomputed
    }

    /// Every compared claim, including clean and deferred subjects, sorted by immutable identifier.
    #[must_use]
    pub fn subjects(&self) -> &[ClaimMergeEvaluation] {
        &self.subjects
    }
}
