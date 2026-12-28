use super::{Membership, SetExtent};

/// Explicit memberships and completeness evidence consumed by the generic set arbiter.
pub(crate) trait MembershipEvidence<T> {
    /// Each explicitly named member and its included or excluded assertion.
    fn explicit_memberships<'a>(&'a self) -> impl Iterator<Item = (&'a T, Membership)>
    where
        T: 'a;

    /// Completeness assertion about a member that has no explicit assertion here.
    fn implicit_membership(&self, member: &T) -> Option<Membership>;

    /// Checks implicit membership with the original fallible member comparison.
    fn implicit_membership_checked<E>(
        &self,
        member: &T,
        compare: &mut impl FnMut(
            &T,
            &T,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<std::cmp::Ordering, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Membership>, E>;

    /// Whether the assertion specifies the complete set.
    fn extent(&self) -> SetExtent;
}
