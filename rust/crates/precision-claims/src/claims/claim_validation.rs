use precision_binary_model::StageAddress;

use super::error::{ClaimDecisionError, ClaimError};
use crate::{ConflictMember, Element, FactKind, SourceClass};

/// Admits only the identifier derived by the complete validated content.
pub(super) fn validate_claim_identity(
    declared: crate::ClaimId,
    derived: crate::ClaimId,
) -> Result<(), ClaimError> {
    if declared == derived {
        Ok(())
    } else {
        Err(ClaimError::IdMismatch { declared, derived })
    }
}

/// Image-stage relation of one asserted target.
pub(crate) enum ClaimTargetStage {
    /// Destination of a call-site assertion.
    Call,
    /// Destination of a typed reference.
    Reference,
    /// Destination of a switch dispatch.
    Switch,
}

impl ClaimTargetStage {
    /// Admits one target in the subject's image stage.
    ///
    /// # Errors
    /// Original assertion-specific stage mismatch.
    pub(crate) fn validate(
        self,
        element: StageAddress,
        target: StageAddress,
    ) -> Result<(), ClaimError> {
        if target.stage() == element.stage() {
            return Ok(());
        }
        Err(match self {
            Self::Call => ClaimError::TargetStageMismatch { element, target },
            Self::Reference => ClaimError::ReferenceStageMismatch { element, target },
            Self::Switch => ClaimError::SwitchTargetStageMismatch { element, target },
        })
    }
}

/// Admits the disputed member's kind and its explicit or implicit assertion.
///
/// # Errors
/// Original member-kind mismatch or unasserted member.
pub(crate) fn validate_decision_member(
    kind: FactKind,
    member: ConflictMember,
    asserted: bool,
) -> Result<(), ClaimDecisionError> {
    if !matches!(
        (member, kind),
        (ConflictMember::CallTarget { .. }, FactKind::CallTargets)
            | (ConflictMember::SwitchTarget { .. }, FactKind::SwitchTargets)
            | (
                ConflictMember::CrossReference { .. },
                FactKind::CrossReferences
            )
    ) {
        return Err(ClaimDecisionError::MemberKindMismatch { kind, member });
    }
    if !asserted {
        return Err(ClaimDecisionError::MemberNotAsserted { member });
    }
    Ok(())
}

/// Admits decision authority and the assertion's ability to resolve a conflict.
///
/// # Errors
/// Nonhuman source or an assertion that cannot decide a conflict.
pub(crate) fn validate_decision_assertion(
    source: SourceClass,
    kind: FactKind,
    constraint_only: bool,
) -> Result<(), ClaimDecisionError> {
    if source != SourceClass::HumanDecision {
        return Err(ClaimDecisionError::RequiresHuman { found: source });
    }
    if kind == FactKind::Comment || (kind == FactKind::DataType && constraint_only) {
        return Err(ClaimDecisionError::NonDecisionValue { kind });
    }
    Ok(())
}

/// Admits the subject kind and disputed-member image stage.
///
/// # Errors
/// Address-required kind or a disputed member in another image stage.
pub(crate) fn validate_claim_subject(
    element: Element,
    kind: FactKind,
    member: Option<ConflictMember>,
) -> Result<Option<StageAddress>, ClaimError> {
    if let Element::Type { type_id } = element
        && kind.requires_address()
    {
        return Err(ClaimError::AddressRequired { kind, type_id });
    }
    let address = element.address();
    if let Some(address) = address
        && let Some(member) = member
        && member.address().stage() != address.stage()
    {
        return Err(ClaimError::DecisionMemberStageMismatch {
            element: address,
            member,
        });
    }
    Ok(address)
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{FileOffset, InputIdentity, VirtualAddress};
    use precision_types::TypeId;

    use super::*;

    #[test]
    fn only_address_bound_kinds_require_a_binary_subject() {
        let type_id = TypeId::from_digest([7; 32]);
        let element = Element::Type { type_id };
        for kind in [
            FactKind::Name,
            FactKind::Comment,
            FactKind::CallingConvention,
            FactKind::DataType,
        ] {
            assert_eq!(validate_claim_subject(element, kind, None).unwrap(), None);
        }
        for kind in [
            FactKind::Prototype,
            FactKind::NoReturn,
            FactKind::FunctionBoundaries,
            FactKind::CallTargets,
            FactKind::CrossReferences,
            FactKind::SwitchLayout,
            FactKind::SwitchTargets,
        ] {
            assert!(
                matches!(validate_claim_subject(element, kind, None), Err(ClaimError::AddressRequired { kind: found, type_id: found_type }) if found == kind && found_type == type_id)
            );
        }
    }

    #[test]
    fn disputed_members_share_the_subject_stage_without_requiring_its_address() {
        let address = StageAddress::RuntimeImage(VirtualAddress::new(0x1000));
        let element = Element::new(InputIdentity::of_content(b"subject"), address);
        let member = ConflictMember::CallTarget {
            target: StageAddress::RuntimeImage(VirtualAddress::new(0x2000)),
        };
        assert_eq!(
            validate_claim_subject(element, FactKind::CallTargets, Some(member)).unwrap(),
            Some(address)
        );
        let member = ConflictMember::CallTarget {
            target: StageAddress::FileImage(FileOffset::new(0x2000)),
        };
        assert!(
            matches!(validate_claim_subject(element, FactKind::CallTargets, Some(member)), Err(ClaimError::DecisionMemberStageMismatch { element: found, member: found_member }) if found == address && found_member == member)
        );
    }

    #[test]
    fn decision_authority_precedes_comment_and_constraint_eligibility() {
        for (kind, constraint_only) in [(FactKind::Comment, false), (FactKind::DataType, true)] {
            assert!(matches!(
                validate_decision_assertion(SourceClass::DebugInformation, kind, constraint_only),
                Err(ClaimDecisionError::RequiresHuman {
                    found: SourceClass::DebugInformation
                })
            ));
            assert!(
                matches!(validate_decision_assertion(SourceClass::HumanDecision, kind, constraint_only), Err(ClaimDecisionError::NonDecisionValue { kind: found }) if found == kind)
            );
        }
        for kind in [FactKind::Name, FactKind::DataType, FactKind::CallTargets] {
            assert_eq!(
                validate_decision_assertion(SourceClass::HumanDecision, kind, false).unwrap(),
                ()
            );
        }
    }
}
