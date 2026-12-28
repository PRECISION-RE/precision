use super::CrossReference;
use crate::value::{Membership, MembershipEvidence, SetExtent};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Explicit addition or removal of one reference, without closing the reference set.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    bon::Builder,
    Serialize,
    Deserialize,
    WireModel,
    WireSource,
)]
#[serde(deny_unknown_fields)]
#[wire(view = ReferenceAssertionView)]
#[wire_source(error = ReferenceAssertionSourceError, constructed, buffered_error = ReferenceAssertionBufferedSourceError)]
pub struct ReferenceAssertion {
    reference: CrossReference,
    membership: Membership,
}

impl ReferenceAssertion {
    /// Reference whose membership is asserted.
    #[must_use]
    pub const fn reference(self) -> CrossReference {
        self.reference
    }

    /// Included or excluded membership asserted for this reference.
    #[must_use]
    pub const fn membership(self) -> Membership {
        self.membership
    }
}

impl MembershipEvidence<CrossReference> for ReferenceAssertion {
    fn explicit_memberships<'a>(&'a self) -> impl Iterator<Item = (&'a CrossReference, Membership)>
    where
        CrossReference: 'a,
    {
        std::iter::once((&self.reference, self.membership))
    }
    fn implicit_membership(&self, _: &CrossReference) -> Option<Membership> {
        None
    }
    fn implicit_membership_checked<E>(
        &self,
        _: &CrossReference,
        _: &mut impl FnMut(
            &CrossReference,
            &CrossReference,
            &mut dyn FnMut() -> Result<(), E>,
        ) -> Result<std::cmp::Ordering, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Membership>, E> {
        checkpoint()?;
        Ok(None)
    }
    fn extent(&self) -> SetExtent {
        SetExtent::Open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::CrossReferenceKind;
    use precision_binary_model::{StageAddress, VirtualAddress};
    #[test]
    fn reference_assertions_never_imply_other_memberships_or_completeness() {
        let reference = CrossReference::builder()
            .target(StageAddress::RuntimeImage(VirtualAddress::new(7)))
            .kind(CrossReferenceKind::Data)
            .build();
        for membership in [Membership::Included, Membership::Excluded] {
            let assertion = ReferenceAssertion::builder()
                .reference(reference)
                .membership(membership)
                .build();
            assert_eq!(assertion.reference(), reference);
            assert_eq!(assertion.membership(), membership);
            assert_eq!(
                assertion.explicit_memberships().collect::<Vec<_>>(),
                [(&reference, membership)]
            );
            assert_eq!(assertion.implicit_membership(&reference), None);
            assert_eq!(
                assertion.implicit_membership_checked(
                    &reference,
                    &mut |left, right, _| Ok::<_, ()>(left.cmp(right)),
                    &mut || Ok::<_, ()>(()),
                ),
                Ok(None),
            );
            assert!(matches!(
                assertion.implicit_membership_checked(
                    &reference,
                    &mut |left, right, _| Ok::<_, &str>(left.cmp(right)),
                    &mut || Err("stop"),
                ),
                Err("stop")
            ));
            assert_eq!(assertion.extent(), SetExtent::Open);
            assert_eq!(
                serde_json::from_str::<ReferenceAssertion>(
                    &serde_json::to_string(&assertion).unwrap()
                )
                .unwrap(),
                assertion
            );
        }
    }
}
