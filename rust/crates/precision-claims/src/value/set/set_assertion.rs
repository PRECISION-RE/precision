use super::{Membership, MembershipEvidence, SetExtent};
use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Sorted and unique on every entry path. The source constructor keeps its admitted allocation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, WireModel)]
#[serde(transparent)]
#[wire(view = MembersView)]
struct Members<T>(Vec<T>);

impl<T: Ord> From<BTreeSet<T>> for Members<T> {
    fn from(members: BTreeSet<T>) -> Self {
        Self(members.into_iter().collect())
    }
}

impl<'de, T: Ord + Deserialize<'de>> Deserialize<'de> for Members<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeSet::<T>::deserialize(deserializer).map(Self::from)
    }
}

/// Canonical named members and the assertion's open or closed extent.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    bon::Builder,
    Serialize,
    Deserialize,
    WireModel,
)]
#[serde(deny_unknown_fields)]
#[wire(view = SetAssertionView)]
pub struct SetAssertion<T: Ord> {
    #[builder(with = |members: BTreeSet<T>| Members::from(members))]
    members: Members<T>,
    extent: SetExtent,
}

impl<T: Ord> SetAssertion<T> {
    /// Keeps the original allocation after source validation proved strict order.
    pub(super) const fn from_canonical(members: Vec<T>, extent: SetExtent) -> Self {
        Self {
            members: Members(members),
            extent,
        }
    }

    /// Named members in deterministic order, without duplicates.
    #[must_use]
    pub const fn members(&self) -> &[T] {
        self.members.0.as_slice()
    }

    /// Whether members outside the named set are excluded.
    #[must_use]
    pub const fn extent(&self) -> SetExtent {
        self.extent
    }

    /// Asserted membership; an open assertion has no opinion on unnamed members.
    #[must_use]
    pub fn membership(&self, member: &T) -> Option<Membership> {
        self.extent
            .membership(self.members().binary_search(member).is_ok())
    }
}

impl<T: Ord> MembershipEvidence<T> for SetAssertion<T> {
    fn explicit_memberships<'a>(&'a self) -> impl Iterator<Item = (&'a T, Membership)>
    where
        T: 'a,
    {
        self.members()
            .iter()
            .map(|member| (member, Membership::Included))
    }

    fn implicit_membership(&self, member: &T) -> Option<Membership> {
        if self.members().binary_search(member).is_ok() {
            None
        } else {
            self.extent.membership(false)
        }
    }

    fn implicit_membership_checked<E>(
        &self,
        member: &T,
        compare: &mut impl FnMut(
            &T,
            &T,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<std::cmp::Ordering, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Membership>, E> {
        checkpoint()?;
        for candidate in self.members() {
            checkpoint()?;
            match compare(candidate, member, checkpoint)? {
                std::cmp::Ordering::Equal => return Ok(None),
                std::cmp::Ordering::Greater => break,
                std::cmp::Ordering::Less => {}
            }
        }
        Ok(self.extent.membership(false))
    }

    fn extent(&self) -> SetExtent {
        self.extent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn open_assertions_contribute_members_and_closed_assertions_also_exclude() {
        let open = SetAssertion::builder()
            .members(BTreeSet::from([7, 9]))
            .extent(SetExtent::Open)
            .build();
        let closed = SetAssertion::builder()
            .members(open.members().iter().copied().collect())
            .extent(SetExtent::Closed)
            .build();
        for member in [7, 9] {
            assert_eq!(open.membership(&member), Some(Membership::Included));
            assert_eq!(closed.membership(&member), Some(Membership::Included));
        }
        assert_eq!(open.membership(&8), None);
        assert_eq!(closed.membership(&8), Some(Membership::Excluded));
        assert_ne!(open, closed);
    }

    #[test]
    fn an_empty_closed_assertion_excludes_every_member() {
        let empty = SetAssertion::<u32>::builder()
            .members(BTreeSet::new())
            .extent(SetExtent::Closed)
            .build();
        assert_eq!(empty.membership(&0), Some(Membership::Excluded));
        let encoded = serde_json::to_string(&empty).unwrap();
        assert_eq!(
            serde_json::from_str::<SetAssertion<u32>>(&encoded).unwrap(),
            empty
        );
        assert_eq!(empty.members(), &[] as &[u32]);
    }

    #[test]
    fn checked_implicit_membership_matches_open_and_closed_semantics_and_stops() {
        for extent in [SetExtent::Open, SetExtent::Closed] {
            let assertion = SetAssertion::builder()
                .members(BTreeSet::from([7, 9, 11]))
                .extent(extent)
                .build();
            for member in [6, 7, 8, 9, 10, 11, 12] {
                let actual = assertion
                    .implicit_membership_checked(
                        &member,
                        &mut |left, right, _| Ok::<_, ()>(left.cmp(right)),
                        &mut || Ok::<_, ()>(()),
                    )
                    .unwrap();
                assert_eq!(actual, assertion.implicit_membership(&member));
            }
            let mut checks = 0;
            let stopped = assertion.implicit_membership_checked(
                &12,
                &mut |left, right, _| Ok::<_, &str>(left.cmp(right)),
                &mut || {
                    checks += 1;
                    if checks == 3 { Err("stop") } else { Ok(()) }
                },
            );
            assert!(matches!(stopped, Err("stop")));
            assert_eq!(checks, 3);
        }
    }

    #[test]
    fn decoded_assertions_canonicalize_order_and_duplicates_and_refuse_unknown_fields() {
        let assertion: SetAssertion<u32> =
            serde_json::from_str(r#"{"members":[9,7,9],"extent":"open"}"#).unwrap();
        assert_eq!(assertion.members(), [7, 9]);
        assert_eq!(
            serde_json::to_string(&assertion).unwrap(),
            r#"{"members":[7,9],"extent":"open"}"#
        );
        assert!(
            serde_json::from_str::<SetAssertion<u32>>(
                r#"{"members":[],"extent":"open","extra":true}"#
            )
            .is_err()
        );
    }

    proptest! {
        #[test]
        fn member_order_and_repetition_do_not_change_an_assertion(values in prop::collection::vec(0_u32..100,0..50)) {
            let members: BTreeSet<_> = values.iter().copied().collect();
            let assertion = SetAssertion::builder().members(members).extent(SetExtent::Open).build();
            let mut repeated = values.clone();
            repeated.reverse(); repeated.extend(values);
            let same = SetAssertion::builder().members(repeated.into_iter().collect()).extent(SetExtent::Open).build();
            prop_assert_eq!(assertion, same);
        }
    }
    #[test]
    fn set_views_separate_explicit_members_from_closed_implicit_exclusions() {
        for extent in [SetExtent::Open, SetExtent::Closed] {
            let assertion = SetAssertion::builder()
                .members(BTreeSet::from([7]))
                .extent(extent)
                .build();
            assert_eq!(
                assertion.explicit_memberships().collect::<Vec<_>>(),
                [(&7, Membership::Included)]
            );
            assert_eq!(assertion.implicit_membership(&7), None);
            let outside = if extent == SetExtent::Closed {
                Some(Membership::Excluded)
            } else {
                None
            };
            assert_eq!(assertion.implicit_membership(&9), outside);
            assert_eq!(MembershipEvidence::extent(&assertion), extent);
        }
    }
}
