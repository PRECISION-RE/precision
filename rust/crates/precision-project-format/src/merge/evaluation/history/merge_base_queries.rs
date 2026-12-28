use std::collections::{BTreeMap, BTreeSet};

use precision_version_control::{RevisionId, VersionControl};

use super::HistoricalMergeError;

pub(super) struct MergeBaseQueries<'a> {
    version_control: &'a dyn VersionControl,
    pairs: BTreeMap<(RevisionId, RevisionId), Vec<RevisionId>>,
}

impl<'a> MergeBaseQueries<'a> {
    pub(super) fn new(version_control: &'a dyn VersionControl) -> Self {
        Self {
            version_control,
            pairs: BTreeMap::new(),
        }
    }

    pub(super) fn pairwise(
        &mut self,
        first: &RevisionId,
        second: &RevisionId,
    ) -> Result<Vec<RevisionId>, HistoricalMergeError> {
        let key = if first <= second {
            (first.clone(), second.clone())
        } else {
            (second.clone(), first.clone())
        };
        if let Some(bases) = self.pairs.get(&key) {
            return Ok(bases.clone());
        }
        let mut bases = self
            .version_control
            .merge_bases(&key.0, &key.1)
            .map_err(|source| HistoricalMergeError::PairwiseBase {
                first: key.0.clone(),
                second: key.1.clone(),
                source: Box::new(source).into(),
            })?;
        bases.sort();
        bases.dedup();
        self.pairs.insert(key, bases.clone());
        Ok(bases)
    }

    pub(super) fn common(
        &mut self,
        revisions: &[RevisionId],
    ) -> Result<Vec<RevisionId>, HistoricalMergeError> {
        let Some((first, remaining)) = revisions.split_first() else {
            return Ok(Vec::new());
        };
        let mut common = vec![first.clone()];
        for revision in remaining {
            let mut candidates = BTreeSet::new();
            for base in &common {
                candidates.extend(self.pairwise(base, revision)?);
            }
            common.clear();
            for candidate in &candidates {
                let mut dominated = false;
                for other in &candidates {
                    if candidate != other && self.pairwise(candidate, other)?.contains(candidate) {
                        dominated = true;
                        break;
                    }
                }
                if !dominated {
                    common.push(candidate.clone());
                }
            }
        }
        Ok(common)
    }
}
