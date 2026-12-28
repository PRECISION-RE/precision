use std::collections::BTreeMap;

use super::disagreement::Disagreement;
use crate::explanation::ExplanationClass;

/// The result of comparing two decoders over a run of bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComparisonReport {
    positions: u64,
    disagreements: Vec<Disagreement>,
}

#[bon::bon]
impl ComparisonReport {
    #[builder]
    pub(super) fn new(positions: u64, disagreements: Vec<Disagreement>) -> Self {
        Self {
            positions,
            disagreements,
        }
    }

    /// Number of positions compared: the entries of the primary decoder's sweep.
    #[must_use]
    pub const fn positions(&self) -> u64 {
        self.positions
    }

    /// Every disagreement, in address order.
    #[must_use]
    pub fn disagreements(&self) -> &[Disagreement] {
        &self.disagreements
    }

    /// The disagreements no rule explains.
    pub fn unexplained(&self) -> impl Iterator<Item = &Disagreement> {
        self.disagreements
            .iter()
            .filter(|disagreement| disagreement.explanation().is_none())
    }

    /// Number of disagreements of each explanation class; the unexplained ones are not counted.
    #[must_use]
    pub fn explained_by_class(&self) -> BTreeMap<ExplanationClass, usize> {
        let mut counts = BTreeMap::new();
        for class in self
            .disagreements
            .iter()
            .filter_map(Disagreement::explanation)
        {
            *counts.entry(class).or_insert(0) += 1;
        }
        counts
    }
}
