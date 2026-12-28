/// Single-valued member merged against an optional ancestor across every real parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberValueMerge<T> {
    kept: T,
    alternatives: Vec<T>,
}

impl<T: Clone + Eq> MemberValueMerge<T> {
    /// Retains one distinct change or the supplied contested value when changes diverge.
    /// Alternatives contain distinct changes in first-observed order; unchanged ancestor values are excluded.
    #[must_use]
    pub fn merge(base: Option<&T>, first: &T, remaining: &[&T], contested: &T) -> Self {
        let mut changed = Vec::new();
        for value in std::iter::once(first).chain(remaining.iter().copied()) {
            if base != Some(value) && !changed.contains(value) {
                changed.push(value.clone());
            }
        }
        match changed.as_slice() {
            [] => Self {
                kept: base.unwrap_or(contested).clone(),
                alternatives: Vec::new(),
            },
            [only] => Self {
                kept: only.clone(),
                alternatives: Vec::new(),
            },
            _ => Self {
                kept: contested.clone(),
                alternatives: changed,
            },
        }
    }

    /// Effective member value.
    #[must_use]
    pub const fn kept(&self) -> &T {
        &self.kept
    }

    /// Distinct divergent changes, empty for a clean merge.
    #[must_use]
    pub fn alternatives(&self) -> &[T] {
        &self.alternatives
    }
}

#[cfg(test)]
mod tests {
    use super::MemberValueMerge;

    #[test]
    fn unchanged_and_duplicate_parents_cannot_create_a_contest() {
        for (base, first, rest, kept) in [
            (Some(0), 0, vec![0, 0], 0),
            (Some(0), 1, vec![0, 1], 1),
            (Some(0), 0, vec![1, 0], 1),
            (None, 1, vec![1, 1], 1),
            (None, 1, vec![], 1),
            (Some(0), 0, vec![], 0),
        ] {
            let rest: Vec<_> = rest.iter().collect();
            let merged = MemberValueMerge::merge(base.as_ref(), &first, &rest, &0);
            assert_eq!(merged.kept(), &kept);
            assert_eq!(merged.alternatives(), [] as [i32; 0]);
        }
    }

    #[test]
    fn every_divergent_parent_is_retained_without_an_order_based_winner() {
        for values in [
            [1, 2, 3],
            [1, 3, 2],
            [2, 1, 3],
            [2, 3, 1],
            [3, 1, 2],
            [3, 2, 1],
        ] {
            let merged =
                MemberValueMerge::merge(Some(&0), &values[0], &[&values[1], &values[2]], &0);
            assert_eq!(merged.kept(), &0);
            let mut alternatives = merged.alternatives().to_vec();
            alternatives.sort_unstable();
            assert_eq!(alternatives, [1, 2, 3]);
        }
        let added = MemberValueMerge::merge(None, &0, &[&1], &0);
        assert_eq!(added.kept(), &0);
        assert_eq!(added.alternatives(), [0, 1]);
    }
}
