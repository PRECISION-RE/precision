use petgraph::unionfind::UnionFind;

/// Connected nonempty half-open intervals, with ownership shared across isolated partitions.
/// Owner indices come from the enumeration of the collection sized by `owners`.
pub(in crate::arbitration) fn overlap_components(
    owners: usize,
    partitions: impl IntoIterator<Item = Vec<(u64, u64, usize)>>,
) -> Vec<usize> {
    let mut components = UnionFind::<usize>::new(owners);
    for mut partition in partitions {
        partition.sort_unstable();
        let mut frontier: Option<(u64, usize)> = None;
        for (start, end, owner) in partition {
            if start >= end {
                continue;
            }
            if let Some((previous_end, previous)) = frontier
                && start < previous_end
            {
                // Both indices refer to the enumerated owner collection.
                components.union(previous, owner);
                if end > previous_end {
                    frontier = Some((end, owner));
                }
            } else {
                frontier = Some((end, owner));
            }
        }
    }
    components.into_labeling()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partitions_adjacency_empty_ranges_and_discontiguous_owners_remain_distinct() {
        let labels = overlap_components(
            6,
            [
                vec![(0, 4, 0), (4, 8, 1), (3, 3, 2), (8, 10, 3), (9, 12, 4)],
                vec![(0, 4, 5), (3, 5, 1), (4, 6, 4)],
            ],
        );
        assert_ne!(labels[0], labels[1]);
        assert_ne!(labels[2], labels[0]);
        assert_ne!(labels[2], labels[1]);
        assert_eq!(labels[1], labels[3]);
        assert_eq!(labels[3], labels[4]);
        assert_eq!(labels[4], labels[5]);
    }
    proptest::proptest! {
        #[test]
        fn connected_labels_match_an_independent_pairwise_graph(intervals in proptest::collection::vec((0u8..32, 0u8..32, 0u8..3), 0..40)) {
            let partitions = (0..3).map(|partition| intervals.iter().enumerate().filter_map(|(owner, &(start, end, group))| {
                (group == partition).then_some((u64::from(start), u64::from(end), owner))
            }).collect());
            let labels = overlap_components(intervals.len(), partitions);
            for left in 0..intervals.len() {
                let mut reached = std::collections::BTreeSet::from([left]);
                let mut pending = vec![left];
                while let Some(owner) = pending.pop() {
                    let (start, end, group) = intervals[owner];
                    for (next, &(other_start, other_end, other_group)) in intervals.iter().enumerate() {
                        if start < end && other_start < other_end && group == other_group
                            && start < other_end && other_start < end && reached.insert(next) { pending.push(next); }
                    }
                }
                for right in 0..intervals.len() { proptest::prop_assert_eq!(labels[left] == labels[right], reached.contains(&right)); }
            }
        }
    }
}
