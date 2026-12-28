use std::collections::{BTreeMap, BTreeSet};

use crate::{MergeEvidence, MergeRecord, MergeRecordError, MergeRecordId, MergeRecordSetMerge};

/// Exact generated evidence and committed identity membership for parsed subject comparison.
pub(in crate::merge::evaluation) struct MergeEvaluationRecords<'a> {
    generated: BTreeMap<MergeRecordId, &'a MergeEvidence>,
    committed: BTreeSet<MergeRecordId>,
}

impl<'a> MergeEvaluationRecords<'a> {
    pub(in crate::merge::evaluation) fn new(
        recomputed: &'a MergeRecordSetMerge,
        committed: &[MergeRecord],
    ) -> Result<Self, MergeRecordError> {
        let mut generated = BTreeMap::new();
        for record in recomputed.records() {
            let identity = record.identity()?;
            if recomputed.generated_record_ids().contains(&identity) {
                generated.insert(identity, record.evidence());
            }
        }
        let committed = committed
            .iter()
            .map(MergeRecord::identity)
            .collect::<Result<_, _>>()?;
        Ok(Self {
            generated,
            committed,
        })
    }

    pub(in crate::merge::evaluation) fn generated(
        &self,
    ) -> impl Iterator<Item = (MergeRecordId, &MergeEvidence)> {
        self.generated
            .iter()
            .map(|(identity, evidence)| (*identity, *evidence))
    }

    pub(in crate::merge::evaluation) fn contains_committed(&self, identity: MergeRecordId) -> bool {
        self.committed.contains(&identity)
    }
}
