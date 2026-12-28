use std::collections::BTreeSet;

use precision_claims::{Claim, ClaimId};
use precision_resource_bounds::ResourceBounds;

use crate::{ClaimState, EntityFile, MergeError, MergeEvidence, MergeRecord, MergeRecordSetMerge};

/// Canonical all-parent entity content and evidence, without binary side diagnostics.
pub(in crate::merge) struct EntityContentMerge {
    pub(in crate::merge) merged: EntityFile,
    pub(in crate::merge) contested: Vec<ClaimId>,
    pub(in crate::merge) records: MergeRecordSetMerge,
}

impl EntityContentMerge {
    pub(in crate::merge) fn merge(
        base: Option<&EntityFile>,
        first: &EntityFile,
        remaining: &[&EntityFile],
        bounds: &ResourceBounds,
    ) -> Result<Self, MergeError> {
        let element = first.element();
        let empty = EntityFile::empty(element);
        let base = base.unwrap_or(&empty);
        let parents: Vec<_> = std::iter::once(first)
            .chain(remaining.iter().copied())
            .collect();
        if base.element() != element || parents.iter().any(|file| file.element() != element) {
            return Err(MergeError::ElementMismatch);
        }
        let ids: BTreeSet<_> = std::iter::once(base)
            .chain(parents.iter().copied())
            .flat_map(|file| file.claims().iter().map(Claim::id))
            .collect();
        let mut claims = Vec::with_capacity(ids.len());
        let mut contested = Vec::new();
        let mut generated = Vec::new();
        for id in ids {
            let ancestor = base.get(&id);
            let base_state = ClaimState::of(ancestor);
            let first_state = ClaimState::of(first.get(&id));
            let remaining_states: Vec<_> = remaining
                .iter()
                .map(|file| ClaimState::of(file.get(&id)))
                .collect();
            let (state, conflict) =
                ClaimState::merge_parents(base_state, first_state, &remaining_states);
            if conflict {
                contested.push(id);
                generated.push(
                    MergeRecord::builder()
                        .merge(MergeEvidence::ClaimDeletion {
                            element,
                            claim: id,
                            base: base_state,
                            kept: state,
                        })
                        .bounds(bounds)
                        .build()?,
                );
            }
            let source = ancestor.or_else(|| parents.iter().find_map(|file| file.get(&id)));
            if let (Some(status), Some(claim)) = (state.status(), source) {
                claims.push(claim.clone().with_status(status));
            }
        }
        let parent_records: Vec<_> = remaining.iter().map(|file| file.records()).collect();
        let records = MergeRecordSetMerge::merge_parents(
            base.records(),
            first.records(),
            &parent_records,
            generated,
            bounds,
        )?;
        let merged = EntityFile::builder()
            .element(element)
            .claims(claims)
            .records(records.records().cloned().collect())
            .build()
            .map_err(MergeError::WriteEntity)?;
        merged
            .to_bytes_bounded(bounds)
            .map_err(MergeError::WriteEntity)?;
        Ok(Self {
            merged,
            contested,
            records,
        })
    }
}
