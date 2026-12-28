use std::{fmt, str::FromStr};

use super::conflict_member::ConflictMember;
use super::error::ConflictIdParseError;
use precision_binary_model::InputIdentity;
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

use super::conflict_category::ConflictCategory;
use crate::claims::{CONFLICT_ID_DOMAIN, ClaimId, IdHasher};
use crate::facts::FactKey;

/// Stable identifier of a conflict, derived from its fact slot, its category and the claims involved.
///
/// Written as 64 lowercase hexadecimal characters, so every surface names a conflict the same way.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ConflictId(InputIdentity);

impl WireValue for ConflictId {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.0, visitor)
    }
}

impl ConflictId {
    /// Visits the canonical lowercase digest text within its fixed scalar buffer.
    pub fn with_hexadecimal_text<R>(&self, visitor: impl FnOnce(&str) -> R) -> R {
        self.0.with_hexadecimal_text(visitor)
    }

    /// Identifier of the conflict of `category` over `fact` between `claims`, which must be sorted.
    #[must_use]
    pub(crate) fn derive(fact: &FactKey, category: ConflictCategory, claims: &[ClaimId]) -> Self {
        match Self::derive_checked(fact, category, claims, &mut || {
            Ok::<_, std::convert::Infallible>(())
        }) {
            Ok(identity) => identity,
            Err(never) => match never {},
        }
    }

    /// Identifier for one disputed set member, distinct from every whole-slot conflict.
    pub(crate) fn derive_member(
        fact: &FactKey,
        category: ConflictCategory,
        claims: &[ClaimId],
        member: ConflictMember,
    ) -> Self {
        match Self::derive_member_checked(fact, category, claims, member, &mut || {
            Ok::<_, std::convert::Infallible>(())
        }) {
            Ok(identity) => identity,
            Err(never) => match never {},
        }
    }

    /// Hashes a whole-slot identity without hiding its participant traversal.
    ///
    /// The caller admits the hasher workspace for the duration of this call.
    pub(crate) fn derive_checked<E>(
        fact: &FactKey,
        category: ConflictCategory,
        claims: &[ClaimId],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, E> {
        Ok(Self(InputIdentity::from_digest(
            Self::fields_checked(fact, category, claims, checkpoint)?.finish(),
        )))
    }

    /// Hashes a member identity under the same original checkpoint.
    ///
    /// The caller admits the hasher workspace for the duration of this call.
    pub(crate) fn derive_member_checked<E>(
        fact: &FactKey,
        category: ConflictCategory,
        claims: &[ClaimId],
        member: ConflictMember,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut hasher = Self::fields_checked(fact, category, claims, checkpoint)?;
        checkpoint()?;
        hasher.conflict_member(member);
        Ok(Self(InputIdentity::from_digest(hasher.finish())))
    }

    fn fields_checked<E>(
        fact: &FactKey,
        category: ConflictCategory,
        claims: &[ClaimId],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<IdHasher, E> {
        checkpoint()?;
        let mut hasher = IdHasher::new(CONFLICT_ID_DOMAIN);
        hasher.fact_key(fact);
        hasher.text(category.name());
        hasher.number(claims.len() as u64);
        for claim in claims {
            checkpoint()?;
            hasher.digest(claim.digest());
        }
        Ok(hasher)
    }
}

impl fmt::Display for ConflictId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, formatter)
    }
}

impl fmt::Debug for ConflictId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "ConflictId({self})")
    }
}

impl FromStr for ConflictId {
    type Err = ConflictIdParseError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self).map_err(ConflictIdParseError::new)
    }
}

impl precision_wire_model::SourceModel for ConflictId {
    type Error = precision_binary_model::InputIdentitySourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <precision_binary_model::InputIdentity as precision_wire_model::SourceModel>::classify_source_failure(source)
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        <precision_binary_model::InputIdentity as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::SourceNode<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        crate::identity_source::project_identity(operation, source, visitor, Self)
    }
}

crate::identity_source::identity_constructions!(ConflictId, ConflictId);

#[cfg(test)]
mod tests {
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};

    use super::{ClaimId, ConflictCategory, ConflictId};
    use crate::facts::{Element, FactKey, FactKind};

    fn fact() -> FactKey {
        FactKey::builder()
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .kind(FactKind::Name)
            .build()
    }

    #[test]
    fn canonical_conflict_identifiers_parse_without_changing_the_digest() {
        use precision_wire_model::{WireNode, WireText};
        use std::ops::ControlFlow;

        let id = ConflictId::derive(&fact(), ConflictCategory::EvidenceDisagreement, &[]);
        id.with_hexadecimal_text(|text| assert_eq!(text, id.to_string()));
        let projected = precision_wire_model::project(&id, &mut |node| {
            let WireNode::Text(WireText::Characters(text)) = node else {
                panic!("conflict identifier is hexadecimal characters")
            };
            let mut decoded = String::new();
            assert!(
                text.visit_characters(&mut |character| {
                    decoded.push(character);
                    ControlFlow::Continue(())
                })
                .is_continue()
            );
            assert_eq!(decoded, id.to_string());
            assert_eq!(text.utf8_len(), decoded.len());
            ControlFlow::Continue(())
        });
        assert!(matches!(
            projected,
            Ok(precision_wire_model::Projection::Completed)
        ));
        assert_eq!(id.to_string().parse::<ConflictId>(), Ok(id));
        assert_eq!(
            serde_json::from_str::<ConflictId>(&serde_json::to_string(&id).unwrap()).unwrap(),
            id
        );
        for malformed in [
            String::new(),
            "0".repeat(63),
            "G".repeat(64),
            "A".repeat(64),
        ] {
            assert!(malformed.parse::<ConflictId>().is_err());
            assert!(
                serde_json::from_str::<ConflictId>(&serde_json::to_string(&malformed).unwrap())
                    .is_err()
            );
        }
    }

    #[test]
    fn the_same_inputs_derive_the_same_identifier() {
        let claims = [ClaimId::from_digest([1; 32]), ClaimId::from_digest([2; 32])];
        assert_eq!(
            ConflictId::derive(&fact(), ConflictCategory::EvidenceDisagreement, &claims),
            ConflictId::derive(&fact(), ConflictCategory::EvidenceDisagreement, &claims)
        );
    }

    #[test]
    fn checked_identity_preserves_fields_and_stops_inside_participants() {
        let claims = [ClaimId::from_digest([1; 32]), ClaimId::from_digest([2; 32])];
        let category = ConflictCategory::EvidenceDisagreement;
        let mut checks = 0;
        let checked = ConflictId::derive_checked(&fact(), category, &claims, &mut || {
            checks += 1;
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(checked, ConflictId::derive(&fact(), category, &claims));
        assert_eq!(checks, claims.len() + 1);
        let mut checks = 0;
        let stopped = ConflictId::derive_checked(&fact(), category, &claims, &mut || {
            checks += 1;
            if checks == 2 { Err("stop") } else { Ok(()) }
        });
        assert!(matches!(stopped, Err("stop")));
        assert_eq!(checks, 2);
        let member = crate::ConflictMember::CallTarget {
            target: StageAddress::RuntimeImage(VirtualAddress::new(7)),
        };
        let mut checkpoint = || Ok::<(), ()>(());
        assert_eq!(
            ConflictId::derive_member_checked(&fact(), category, &claims, member, &mut checkpoint)
                .unwrap(),
            ConflictId::derive_member(&fact(), category, &claims, member),
        );
    }

    #[test]
    fn another_category_or_claim_set_derives_another_identifier() {
        let claims = [ClaimId::from_digest([1; 32]), ClaimId::from_digest([2; 32])];
        let base = ConflictId::derive(&fact(), ConflictCategory::EvidenceDisagreement, &claims);
        assert_ne!(
            base,
            ConflictId::derive(&fact(), ConflictCategory::DecisionContested, &claims)
        );
        assert_ne!(
            base,
            ConflictId::derive(
                &fact(),
                ConflictCategory::EvidenceDisagreement,
                &claims[..1]
            )
        );
    }
    #[test]
    fn call_target_encoding_is_stable_and_reference_kinds_are_distinct() {
        use crate::{ConflictMember, CrossReference, CrossReferenceKind};
        let claims = [ClaimId::from_digest([1; 32]), ClaimId::from_digest([2; 32])];
        let target = StageAddress::RuntimeImage(VirtualAddress::new(7));
        let call_target = ConflictId::derive_member(
            &fact(),
            ConflictCategory::EvidenceDisagreement,
            &claims,
            ConflictMember::CallTarget { target },
        );
        assert_eq!(
            call_target.to_string(),
            "a7df967445eb9890c54fd50a747418bd1635aa3e743fb45ee24495e2b44149a6"
        );
        let switch_target = ConflictId::derive_member(
            &fact(),
            ConflictCategory::EvidenceDisagreement,
            &claims,
            ConflictMember::SwitchTarget { target },
        );
        assert_ne!(switch_target, call_target);
        assert_ne!(
            switch_target,
            ConflictId::derive(&fact(), ConflictCategory::EvidenceDisagreement, &claims)
        );
        let ids: std::collections::BTreeSet<_> = CrossReferenceKind::ALL
            .into_iter()
            .map(|kind| {
                let reference = CrossReference::builder().target(target).kind(kind).build();
                let id = ConflictId::derive_member(
                    &fact(),
                    ConflictCategory::EvidenceDisagreement,
                    &claims,
                    ConflictMember::CrossReference { reference },
                );
                assert_ne!(id, call_target);
                assert_ne!(id, switch_target);
                assert_ne!(
                    id,
                    ConflictId::derive(&fact(), ConflictCategory::EvidenceDisagreement, &claims)
                );
                id
            })
            .collect();
        assert_eq!(ids.len(), CrossReferenceKind::ALL.len());
    }
}
