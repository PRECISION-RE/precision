use std::ops::Index;

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};

use super::claim_standing::ClaimStanding;
use crate::ClaimId;

/// Claim standings in semantic identity order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ClaimStandings {
    pub(super) entries: Vec<(ClaimId, ClaimStanding)>,
}

impl ClaimStandings {
    /// Number of claims with a standing.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are no standings.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The standing of an exact claim identity.
    #[must_use]
    #[expect(
        clippy::indexing_slicing,
        reason = "a successful search returns a position of the entries"
    )]
    pub fn get(&self, identity: &ClaimId) -> Option<&ClaimStanding> {
        self.entries
            .binary_search_by_key(identity, |(claim, _)| *claim)
            .ok()
            .map(|index| &self.entries[index].1)
    }

    /// Whether an exact claim identity has a standing.
    #[must_use]
    pub fn contains_key(&self, identity: &ClaimId) -> bool {
        self.get(identity).is_some()
    }

    /// Standings in claim identity order.
    pub fn iter(
        &self,
    ) -> impl DoubleEndedIterator<Item = (&ClaimId, &ClaimStanding)> + ExactSizeIterator {
        self.entries
            .iter()
            .map(|(claim, standing)| (claim, standing))
    }

    /// Claim identities in semantic order.
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &ClaimId> + ExactSizeIterator {
        self.entries.iter().map(|(claim, _)| claim)
    }

    /// Standings in their claims' semantic identity order.
    pub fn values(&self) -> impl DoubleEndedIterator<Item = &ClaimStanding> + ExactSizeIterator {
        self.entries.iter().map(|(_, standing)| standing)
    }

    /// Replaces the previous standing of one claim or inserts a new one.
    #[expect(
        clippy::indexing_slicing,
        reason = "a successful search returns a position of the entries"
    )]
    pub(super) fn insert(&mut self, identity: ClaimId, standing: ClaimStanding) {
        match self
            .entries
            .binary_search_by_key(&identity, |(claim, _)| *claim)
        {
            Ok(index) => self.entries[index].1 = standing,
            Err(index) => self.entries.insert(index, (identity, standing)),
        }
    }
}

impl Index<&ClaimId> for ClaimStandings {
    type Output = ClaimStanding;

    #[expect(
        clippy::expect_used,
        reason = "an index panics on an absent key, as the index of a map does"
    )]
    fn index(&self, identity: &ClaimId) -> &Self::Output {
        self.get(identity).expect("claim standing is absent")
    }
}

impl IntoIterator for ClaimStandings {
    type Item = (ClaimId, ClaimStanding);
    type IntoIter = std::vec::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

impl<'a> IntoIterator for &'a ClaimStandings {
    type Item = &'a (ClaimId, ClaimStanding);
    type IntoIter = std::slice::Iter<'a, (ClaimId, ClaimStanding)>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter()
    }
}

impl<const N: usize> From<[(ClaimId, ClaimStanding); N]> for ClaimStandings {
    fn from(entries: [(ClaimId, ClaimStanding); N]) -> Self {
        entries.into_iter().collect()
    }
}

impl FromIterator<(ClaimId, ClaimStanding)> for ClaimStandings {
    fn from_iter<I: IntoIterator<Item = (ClaimId, ClaimStanding)>>(entries: I) -> Self {
        let mut standings = Self::default();
        for (identity, standing) in entries {
            standings.insert(identity, standing);
        }
        standings
    }
}

impl Serialize for ClaimStandings {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.entries.len()))?;
        for (claim, standing) in &self.entries {
            map.serialize_entry(claim, standing)?;
        }
        map.end()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{ClaimId, ClaimStanding, ClaimStandings};

    #[test]
    fn replacement_order_lookup_and_map_serialization_match_the_tree() {
        let first = ClaimId::from_digest([1; 32]);
        let second = ClaimId::from_digest([2; 32]);
        let mut standings = ClaimStandings::default();
        let mut expected = BTreeMap::new();
        for (claim, standing) in [
            (second, ClaimStanding::Tied),
            (first, ClaimStanding::Unranked),
            (second, ClaimStanding::Effective),
        ] {
            standings.insert(claim, standing);
            expected.insert(claim, standing);
        }
        assert_eq!(standings.len(), expected.len());
        assert_eq!(
            standings.iter().collect::<Vec<_>>(),
            expected.iter().collect::<Vec<_>>()
        );
        assert_eq!(
            standings.keys().collect::<Vec<_>>(),
            expected.keys().collect::<Vec<_>>()
        );
        assert_eq!(
            standings.values().collect::<Vec<_>>(),
            expected.values().collect::<Vec<_>>()
        );
        assert_eq!(standings[&second], expected[&second]);
        assert_eq!(
            serde_json::to_value(&standings).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
    }
}
