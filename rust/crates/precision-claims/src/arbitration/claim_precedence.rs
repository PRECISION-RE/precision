use super::assessed_claim::{AssessedClaim, Assessment};
use crate::{ClaimDecision, ClaimId, ConflictMember};
use petgraph::{algo::kosaraju_scc, graph::DiGraph};
use std::collections::{BTreeMap, BTreeSet};

/// Applicable human decision edges; only explicitly examined scopes are superseded.
#[derive(Default)]
pub(super) struct ClaimPrecedence<'a> {
    live: BTreeSet<ClaimId>,
    decisions: BTreeMap<ClaimId, &'a ClaimDecision>,
}

impl<'a> ClaimPrecedence<'a> {
    pub(super) fn collect(assessed: &[AssessedClaim<'a>]) -> Self {
        let mut precedence = Self::default();
        for entry in assessed {
            if !matches!(entry.assessment, Assessment::Live(_)) {
                continue;
            }
            let claim = entry.claim;
            precedence.live.insert(claim.id());
            if let Some(decision) = claim.content().decision() {
                precedence.decisions.insert(claim.id(), decision);
            }
        }
        precedence
    }

    /// Optional membership restriction of one resolution assertion.
    pub(super) fn member_scope(&self, claim: ClaimId) -> Option<ConflictMember> {
        self.decisions
            .get(&claim)
            .and_then(|decision| decision.member())
    }

    /// Whether a resolution assertion participates in this exact membership.
    pub(super) fn applies_to(&self, claim: ClaimId, member: Option<ConflictMember>) -> bool {
        self.member_scope(claim)
            .is_none_or(|scope| Some(scope) == member)
    }

    /// Root components stay eligible, including cycles; incoming components are superseded.
    pub(super) fn suppressed(&self, scope: Option<ConflictMember>) -> BTreeSet<ClaimId> {
        let mut graph = DiGraph::<ClaimId, ()>::new();
        let mut nodes = BTreeMap::new();
        for (id, decision) in &self.decisions {
            if decision.member().is_some() && decision.member() != scope {
                continue;
            }
            let source = *nodes.entry(*id).or_insert_with(|| graph.add_node(*id));
            for predecessor in decision.predecessors() {
                if !self.live.contains(predecessor) {
                    continue;
                }
                let target = *nodes
                    .entry(*predecessor)
                    .or_insert_with(|| graph.add_node(*predecessor));
                graph.update_edge(source, target, ());
            }
        }
        let components = kosaraju_scc(&graph);
        let membership: BTreeMap<_, _> = components
            .iter()
            .enumerate()
            .flat_map(|(component, nodes)| nodes.iter().map(move |node| (*node, component)))
            .collect();
        let incoming: BTreeSet<_> = graph
            .raw_edges()
            .iter()
            .filter_map(|edge| {
                let source = membership.get(&edge.source())?;
                let target = membership.get(&edge.target())?;
                (source != target).then_some(*target)
            })
            .collect();
        components
            .into_iter()
            .enumerate()
            .filter(|(component, _)| incoming.contains(component))
            .flat_map(|(_, nodes)| nodes.into_iter().map(|node| graph[node]))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn decision(predecessors: Vec<ClaimId>) -> ClaimDecision {
        ClaimDecision::builder()
            .conflict("11".repeat(32).parse().unwrap())
            .predecessors(predecessors)
            .build()
            .unwrap()
    }
    #[test]
    fn causal_chains_concurrent_roots_unknown_targets_and_cycles_are_order_independent() {
        let ids = [
            ClaimId::from_digest([1; 32]),
            ClaimId::from_digest([2; 32]),
            ClaimId::from_digest([3; 32]),
            ClaimId::from_digest([4; 32]),
        ];
        let first = decision(vec![ids[0]]);
        let second = decision(vec![ids[1]]);
        let concurrent = decision(vec![ids[0]]);
        let cycle = decision(vec![ids[2]]);
        let mut precedence = ClaimPrecedence {
            live: ids.into_iter().collect(),
            decisions: BTreeMap::from([(ids[1], &first), (ids[2], &second), (ids[3], &concurrent)]),
        };
        assert_eq!(
            precedence.suppressed(None),
            BTreeSet::from([ids[0], ids[1]])
        );
        precedence.live.remove(&ids[0]);
        assert_eq!(precedence.suppressed(None), BTreeSet::from([ids[1]]));
        precedence.decisions = BTreeMap::from([(ids[1], &cycle), (ids[2], &second)]);
        assert!(precedence.suppressed(None).is_empty());
        precedence.decisions.insert(ids[3], &second);
        assert_eq!(
            precedence.suppressed(None),
            BTreeSet::from([ids[1], ids[2]])
        );
    }
}
