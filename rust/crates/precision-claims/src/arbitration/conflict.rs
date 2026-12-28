use super::conflict_member::ConflictMember;
use super::{conflict_wire::ConflictWire, error::ConflictError};
use bon::Builder;
use serde::{Deserialize, Serialize};

use super::conflict_category::ConflictCategory;
use super::conflict_id::ConflictId;
use super::conflict_outcome::ConflictOutcome;
use super::error::ConstraintViolation;
use crate::claims::ClaimId;
use crate::facts::FactKey;

/// Arbitration disagreement or cross-fact consistency failure with retained evidence.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
#[serde(try_from = "ConflictWire")]
pub struct Conflict {
    id: ConflictId,
    fact: FactKey,
    category: ConflictCategory,
    outcome: ConflictOutcome,
    claims: Vec<ClaimId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    constraint: Option<ConstraintViolation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    member: Option<ConflictMember>,
}

impl Conflict {
    /// Borrows the immutable wire representation.
    #[must_use]
    pub fn wire_view(&self) -> super::ConflictView<'_> {
        super::ConflictView::new(self)
    }

    fn projection(&self) -> super::conflict_projection::ConflictProjection<'_> {
        super::conflict_projection::ConflictProjection {
            id: self.id,
            fact: self.fact,
            category: self.category,
            outcome: &self.outcome,
            claims: &self.claims,
            constraint: self
                .constraint
                .as_ref()
                .map(|value| value as &dyn precision_wire_model::WireValue),
            member: self.member.as_ref(),
        }
    }
    /// Set member disputed within the fact's input image, absent for whole-slot disagreements.
    #[must_use]
    pub const fn member(&self) -> Option<ConflictMember> {
        self.member
    }

    /// Cross-fact failure evidence, absent for a disagreement within one slot.
    #[must_use]
    pub const fn constraint(&self) -> Option<&ConstraintViolation> {
        self.constraint.as_ref()
    }

    /// Identifier of the conflict.
    #[must_use]
    pub const fn id(&self) -> ConflictId {
        self.id
    }

    /// Primary fact slot; a cross-fact constraint names its other slots in the evidence.
    #[must_use]
    pub const fn fact(&self) -> FactKey {
        self.fact
    }

    /// Cause of the conflict.
    #[must_use]
    pub const fn category(&self) -> ConflictCategory {
        self.category
    }

    /// How arbitration left the fact.
    #[must_use]
    pub const fn outcome(&self) -> &ConflictOutcome {
        &self.outcome
    }

    /// Every live claim participating in the conflict, sorted.
    #[must_use]
    pub fn claims(&self) -> &[ClaimId] {
        &self.claims
    }
}

impl precision_wire_model::WireValue for Conflict {
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.projection(), visitor)
    }
}
impl precision_wire_model::WireObject for Conflict {
    fn visit_members(
        &self,
        visitor: &mut precision_wire_model::MemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_members(&self.projection(), visitor)
    }
    fn visit_represented_members(
        &self,
        visitor: &mut precision_wire_model::RepresentedMemberVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireObject::visit_represented_members(&self.projection(), visitor)
    }
}

impl Conflict {
    /// Checks persisted identity, participant ordering and complete chosen support.
    ///
    /// # Errors
    /// [`ConflictError`] when stored identity or support is inconsistent.
    pub fn validate(&self) -> Result<(), ConflictError> {
        if !self.claims.iter().is_sorted_by(|left, right| left < right) {
            return Err(ConflictError::ParticipantOrder);
        }
        let derived = match self.member {
            Some(member) => {
                ConflictId::derive_member(&self.fact, self.category, &self.claims, member)
            }
            None => ConflictId::derive(&self.fact, self.category, &self.claims),
        };
        if derived != self.id {
            return Err(ConflictError::IdMismatch {
                declared: self.id,
                derived,
            });
        }
        if let ConflictOutcome::Chosen { claims } = &self.outcome {
            if !claims.iter().is_sorted_by(|left, right| left < right) {
                return Err(ConflictError::ChosenOrder);
            }
            for claim in claims {
                if self.claims.binary_search(claim).is_err() {
                    return Err(ConflictError::UnknownChosenClaim { claim: *claim });
                }
            }
        }
        Ok(())
    }
}

impl TryFrom<ConflictWire> for Conflict {
    type Error = ConflictError;
    fn try_from(wire: ConflictWire) -> Result<Self, Self::Error> {
        let conflict = Self::builder()
            .id(wire.id)
            .fact(wire.fact)
            .category(wire.category)
            .outcome(wire.outcome)
            .claims(wire.claims)
            .maybe_constraint(wire.constraint)
            .maybe_member(wire.member)
            .build();
        conflict.validate()?;
        Ok(conflict)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Element, FactKind};
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};

    fn stored() -> ConflictWire {
        let fact = FactKey::builder()
            .element(Element::new(
                InputIdentity::of_content(b"image"),
                StageAddress::RuntimeImage(VirtualAddress::new(1)),
            ))
            .kind(FactKind::Name)
            .build();
        let claims = vec![ClaimId::from_digest([1; 32]), ClaimId::from_digest([2; 32])];
        let category = ConflictCategory::EvidenceDisagreement;
        ConflictWire {
            id: ConflictId::derive(&fact, category, &claims),
            fact,
            category,
            outcome: ConflictOutcome::Chosen {
                claims: vec![claims[0]],
            },
            claims,
            constraint: None,
            member: None,
        }
    }

    #[test]
    fn persisted_identity_and_support_are_checked_before_admission() {
        let mut wire = stored();
        wire.id = ConflictId::derive(&wire.fact, ConflictCategory::Refutation, &wire.claims);
        assert!(matches!(
            Conflict::try_from(wire),
            Err(ConflictError::IdMismatch { .. })
        ));
        let mut wire = stored();
        wire.claims.reverse();
        assert!(matches!(
            Conflict::try_from(wire),
            Err(ConflictError::ParticipantOrder)
        ));
        let mut wire = stored();
        wire.claims.push(wire.claims[0]);
        assert!(matches!(
            Conflict::try_from(wire),
            Err(ConflictError::ParticipantOrder)
        ));
        let mut wire = stored();
        wire.outcome = ConflictOutcome::Chosen {
            claims: vec![ClaimId::from_digest([3; 32])],
        };
        assert!(matches!(
            Conflict::try_from(wire),
            Err(ConflictError::UnknownChosenClaim { .. })
        ));
        let mut wire = stored();
        wire.outcome = ConflictOutcome::Chosen {
            claims: vec![wire.claims[1], wire.claims[0]],
        };
        assert!(matches!(
            Conflict::try_from(wire),
            Err(ConflictError::ChosenOrder)
        ));
        let mut wire = stored();
        wire.outcome = ConflictOutcome::Chosen {
            claims: vec![wire.claims[0], wire.claims[0]],
        };
        assert!(matches!(
            Conflict::try_from(wire),
            Err(ConflictError::ChosenOrder)
        ));
    }

    #[test]
    fn whole_slot_and_each_member_identity_round_trip_on_both_image_stages() {
        use crate::{CrossReference, CrossReferenceKind};
        use precision_binary_model::FileOffset;
        for target in [
            StageAddress::FileImage(FileOffset::new(7)),
            StageAddress::RuntimeImage(VirtualAddress::new(7)),
        ] {
            for member in [
                None,
                Some(ConflictMember::CallTarget { target }),
                Some(ConflictMember::SwitchTarget { target }),
                Some(ConflictMember::CrossReference {
                    reference: CrossReference::builder()
                        .target(target)
                        .kind(CrossReferenceKind::Data)
                        .build(),
                }),
            ] {
                let mut wire = stored();
                wire.member = member;
                wire.id = member.map_or_else(
                    || ConflictId::derive(&wire.fact, wire.category, &wire.claims),
                    |member| {
                        ConflictId::derive_member(&wire.fact, wire.category, &wire.claims, member)
                    },
                );
                let conflict = Conflict::try_from(wire).unwrap();
                let json = serde_json::to_value(&conflict).unwrap();
                assert_eq!(
                    serde_json::from_value::<Conflict>(json.clone()).unwrap(),
                    conflict
                );
                let mut altered = json.clone();
                altered["unexpected"] = true.into();
                assert!(serde_json::from_value::<Conflict>(altered).is_err());
                let mut altered = json;
                altered["id"] = "0".repeat(64).into();
                assert!(serde_json::from_value::<Conflict>(altered).is_err());
            }
        }
    }

    fn supported<T>(value: T) -> crate::ValueSupport<T> {
        crate::ValueSupport::builder()
            .value(value)
            .claims(stored().claims)
            .build()
    }

    fn semantic_graph()
    -> std::collections::BTreeMap<precision_types::TypeId, precision_types::TypeDefinition> {
        use precision_binary_model::BitCount;
        use precision_types::{PrimitiveEncoding, TypeDefinition, TypeId, TypeShape};
        std::collections::BTreeMap::from([
            (
                TypeId::from_digest([1; 32]),
                TypeDefinition::builder()
                    .size(BitCount::new(8))
                    .shape(TypeShape::Primitive {
                        encoding: PrimitiveEncoding::SignedInteger,
                    })
                    .build(),
            ),
            (
                TypeId::from_digest([2; 32]),
                TypeDefinition::builder()
                    .size(BitCount::new(16))
                    .shape(TypeShape::Primitive {
                        encoding: PrimitiveEncoding::UnsignedInteger,
                    })
                    .build(),
            ),
        ])
    }

    fn layout_constraints() -> Vec<ConstraintViolation> {
        use crate::{
            DataLayoutIssue, DataTypeAssertion, PrototypeAssertion, PrototypeLayoutIssue,
            ResolvedProperty,
        };
        use precision_abi::ParameterIndex;
        use precision_binary_model::{BitCount, ElementCount};
        use precision_types::{FieldIndex, TypeId};
        let property = ResolvedProperty::builder()
            .fact(stored().fact)
            .support(supported(DataTypeAssertion::Type {
                type_id: TypeId::from_digest([1; 32]),
            }))
            .build();
        let prototype = ResolvedProperty::builder()
            .fact(stored().fact)
            .support(supported(PrototypeAssertion::Type {
                type_id: TypeId::from_digest([1; 32]),
            }))
            .build();
        vec![
            ConstraintViolation::PrototypeLayout {
                issues: vec![PrototypeLayoutIssue::ParameterOutsideCount {
                    index: ParameterIndex::new(2),
                    count: ElementCount::new(1),
                }],
                properties: vec![prototype],
            },
            ConstraintViolation::DataLayout {
                issues: vec![
                    DataLayoutIssue::FieldExtentOverflow {
                        field: FieldIndex::new(1),
                        offset: BitCount::new(u64::MAX),
                        size: BitCount::new(8),
                    },
                    DataLayoutIssue::FieldOutsideType {
                        field: FieldIndex::new(2),
                        end: BitCount::new(16),
                        size: BitCount::new(8),
                    },
                    DataLayoutIssue::OverlappingFields {
                        fields: vec![FieldIndex::new(1), FieldIndex::new(2)],
                    },
                ],
                properties: vec![property],
            },
        ]
    }

    fn evidence_constraints() -> Vec<ConstraintViolation> {
        use crate::{DataTypeAssertion, PrototypeAssertion, ResolvedProperty};
        use precision_types::{IntegerTypeCheck, IntegerValue, TypeComparison, TypeId};
        let first = TypeId::from_digest([1; 32]);
        let graph = semantic_graph();
        let declaration = supported(DataTypeAssertion::Type { type_id: first });
        let property = ResolvedProperty::builder()
            .fact(stored().fact)
            .support(declaration.clone())
            .build();
        let observed = IntegerValue::from_signed_bytes_be(&[1, 0]);
        let comparisons = vec![TypeComparison::compare(
            first,
            TypeId::from_digest([2; 32]),
            &graph,
        )];
        let prototype = supported(PrototypeAssertion::Type { type_id: first });
        vec![
            ConstraintViolation::DataTypeEvidence {
                declarations: vec![declaration],
                evidence: vec![supported(DataTypeAssertion::ObservedInteger {
                    value: observed.clone(),
                })],
                comparisons: comparisons.clone(),
                integers: vec![IntegerTypeCheck::check(&observed, first, &graph)],
                definitions: vec![property.clone()],
            },
            ConstraintViolation::PrototypeEvidence {
                declarations: vec![prototype.clone()],
                evidence: vec![prototype],
                comparisons,
                definitions: vec![property],
            },
        ]
    }

    fn binary_constraints() -> Vec<ConstraintViolation> {
        use crate::{BoundarySupport, ConventionAssertion, FunctionBody};
        use precision_binary_model::{ByteCount, StageRange};
        let cleanup = supported(ConventionAssertion::StackCleanup {
            bytes: ByteCount::new(8),
        });
        let body = FunctionBody::new(vec![
            StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(1)), 8).unwrap(),
        ])
        .unwrap();
        let boundary = BoundarySupport::builder()
            .fact(stored().fact)
            .support(supported(body))
            .build();
        vec![
            ConstraintViolation::CallingConventionProof {
                effective: vec![cleanup.clone()],
                proofs: vec![cleanup],
            },
            ConstraintViolation::FunctionOverlap {
                functions: vec![boundary],
            },
        ]
    }

    #[test]
    fn every_constraint_snapshot_retains_typed_values_and_all_nested_support() {
        let wire = stored();
        let fact = wire.fact;
        let support = wire.claims;
        for constraint in layout_constraints()
            .into_iter()
            .chain(evidence_constraints())
            .chain(binary_constraints())
        {
            let category = ConflictCategory::ConstraintViolation;
            let conflict = Conflict::builder()
                .id(ConflictId::derive(&fact, category, &support))
                .fact(fact)
                .category(category)
                .claims(support.clone())
                .outcome(ConflictOutcome::Chosen {
                    claims: support.clone(),
                })
                .constraint(constraint)
                .build();
            let bytes = serde_json::to_vec(&conflict).unwrap();
            let restored: Conflict = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(restored, conflict);
            assert_eq!(serde_json::to_vec(&restored).unwrap(), bytes);
        }
        let omitted = ConstraintViolation::DataTypeEvidence {
            declarations: Vec::new(),
            evidence: Vec::new(),
            comparisons: Vec::new(),
            integers: Vec::new(),
            definitions: Vec::new(),
        };
        let json = serde_json::to_value(&omitted).unwrap();
        assert!(json.get("comparisons").is_none());
        assert!(json.get("integers").is_none());
        assert!(json.get("definitions").is_none());
        assert_eq!(
            serde_json::from_value::<ConstraintViolation>(json).unwrap(),
            omitted
        );
    }
}
