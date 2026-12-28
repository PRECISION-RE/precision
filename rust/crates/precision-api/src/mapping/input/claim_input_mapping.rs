use connectrpc::{ConnectError, ErrorCode};
use precision_binary_model::{ByteCount, StageAddress};
use precision_claims::{
    CommentText, CrossReference, CrossReferenceKind, FactValue, FunctionBody, Membership, NameRole,
    ReferenceAssertion, ReturnBehavior, SetAssertion, SetExtent, SwitchEntryEncoding, SwitchLayout,
    SymbolName,
};
use precision_contract::precision::annotation::v1 as wire;
use precision_contract::precision::location::v1::StagedAddress;
use precision_resource_bounds::ResourceBounds;

use super::{abi_input_mapping::AbiInputMapping, type_input_mapping::TypeInputMapping};
use crate::{
    RequestValidation,
    mapping::{input_validation::InputValidation, stage_mapping::StageMapping},
};

/// Typed decision inputs validated before canonical domain construction.
#[derive(Debug, Clone, Copy)]
pub struct ClaimInputMapping;
impl ClaimInputMapping {
    /// Canonical retained claim identity with its original typed digest refusal.
    ///
    /// # Errors
    /// `InvalidArgument` when the identity is not canonical lowercase hexadecimal.
    pub fn identity(text: &str) -> Result<precision_claims::ClaimId, ConnectError> {
        text.parse().map_err(|error| {
            ConnectError::new(ErrorCode::InvalidArgument, "the claim identity is invalid")
                .with_source(error)
        })
    }

    /// Validates the contract and collection budgets before constructing an assertion.
    ///
    /// # Errors
    /// Malformed values yield `invalid_argument`; exhausted entry budgets yield `resource_exhausted`.
    pub fn value(
        value: &wire::ClaimValue,
        bounds: &ResourceBounds,
    ) -> Result<FactValue, ConnectError> {
        use wire::claim_value::Value;
        RequestValidation::check(value)?;
        Self::admit(value, bounds)?;
        Ok(
            match value
                .value
                .as_ref()
                .ok_or_else(|| InputValidation::missing("value"))?
            {
                Value::DataType(assertion) => FactValue::DataType {
                    assertion: TypeInputMapping::data(assertion)?,
                },
                Value::Prototype(assertion) => FactValue::Prototype {
                    assertion: TypeInputMapping::prototype(assertion)?,
                },
                Value::CallingConvention(assertion) => FactValue::CallingConvention {
                    assertion: AbiInputMapping::assertion(assertion)?,
                },
                Value::SwitchLayout(layout) => FactValue::SwitchLayout {
                    layout: Self::layout(layout)?,
                },
                Value::SwitchTargets(targets) => FactValue::SwitchTargets {
                    targets: Self::targets(targets)?,
                },
                Value::CallTargets(targets) => FactValue::CallTargets {
                    targets: Self::targets(targets)?,
                },
                Value::CrossReference(assertion) => FactValue::CrossReferences {
                    assertion: Self::reference(assertion)?,
                },
                Value::Name(assertion) => FactValue::Name {
                    name: SymbolName::new(&assertion.name).map_err(InputValidation::of)?,
                    role: match assertion.role.as_known() {
                        Some(wire::NameRole::NAME_ROLE_PRIMARY) => NameRole::Primary,
                        Some(wire::NameRole::NAME_ROLE_ALIAS) => NameRole::Alias,
                        Some(wire::NameRole::NAME_ROLE_UNSPECIFIED) | None => {
                            return Err(InputValidation::enumeration("name.role"));
                        }
                    },
                },
                Value::Comment(text) => FactValue::Comment {
                    text: CommentText::new(text).map_err(InputValidation::of)?,
                },
                Value::FunctionBoundaries(body) => FactValue::FunctionBoundaries {
                    body: FunctionBody::new(
                        body.ranges
                            .iter()
                            .map(StageMapping::parse_range)
                            .collect::<Result<_, _>>()?,
                    )
                    .map_err(InputValidation::of)?,
                },
                Value::NoReturn(behavior) => FactValue::NoReturn {
                    behavior: match behavior.as_known() {
                        Some(wire::ReturnBehavior::RETURN_BEHAVIOR_RETURNS) => {
                            ReturnBehavior::Returns
                        }
                        Some(wire::ReturnBehavior::RETURN_BEHAVIOR_DOES_NOT_RETURN) => {
                            ReturnBehavior::DoesNotReturn
                        }
                        Some(wire::ReturnBehavior::RETURN_BEHAVIOR_UNSPECIFIED) | None => {
                            return Err(InputValidation::enumeration("no_return"));
                        }
                    },
                },
            },
        )
    }

    fn admit(value: &wire::ClaimValue, bounds: &ResourceBounds) -> Result<(), ConnectError> {
        use wire::claim_value::Value;
        let entries = match value.value.as_ref() {
            Some(Value::FunctionBoundaries(body)) => body.ranges.len(),
            Some(Value::SwitchTargets(targets) | Value::CallTargets(targets)) => {
                targets.members.len()
            }
            Some(Value::CallingConvention(assertion)) => AbiInputMapping::entry_count(assertion),
            Some(
                Value::DataType(_)
                | Value::Prototype(_)
                | Value::SwitchLayout(_)
                | Value::CrossReference(_)
                | Value::Name(_)
                | Value::Comment(_)
                | Value::NoReturn(_),
            )
            | None => 0,
        };
        InputValidation::entries(entries, bounds)
    }

    fn address(address: &StagedAddress) -> Result<StageAddress, ConnectError> {
        StageMapping::parse_address(address.stage, address.address)
    }

    fn targets(
        targets: &wire::TargetSetAssertion,
    ) -> Result<SetAssertion<StageAddress>, ConnectError> {
        let extent = match targets.extent.as_known() {
            Some(wire::SetExtent::SET_EXTENT_OPEN) => SetExtent::Open,
            Some(wire::SetExtent::SET_EXTENT_CLOSED) => SetExtent::Closed,
            Some(wire::SetExtent::SET_EXTENT_UNSPECIFIED) | None => {
                return Err(InputValidation::enumeration("targets.extent"));
            }
        };
        Ok(SetAssertion::builder()
            .members(
                targets
                    .members
                    .iter()
                    .map(Self::address)
                    .collect::<Result<_, _>>()?,
            )
            .extent(extent)
            .build())
    }

    fn layout(layout: &wire::SwitchLayoutAssertion) -> Result<SwitchLayout, ConnectError> {
        use wire::switch_layout_assertion::Encoding;
        let encoding = match layout
            .encoding
            .as_ref()
            .ok_or_else(|| InputValidation::missing("layout.encoding"))?
        {
            Encoding::Absolute(true) => SwitchEntryEncoding::Absolute {},
            Encoding::Absolute(false) => {
                return Err(ConnectError::new(
                    ErrorCode::InvalidArgument,
                    "absolute encoding must be true",
                ));
            }
            Encoding::RelativeBase(base) => SwitchEntryEncoding::Relative {
                base: Self::address(base)?,
            },
        };
        SwitchLayout::builder()
            .storage(StageMapping::parse_range(&layout.storage)?)
            .entry_size(ByteCount::new(layout.entry_size))
            .encoding(encoding)
            .build()
            .map_err(InputValidation::of)
    }

    fn reference(assertion: &wire::ReferenceAssertion) -> Result<ReferenceAssertion, ConnectError> {
        let kind = match assertion.kind.as_known() {
            Some(wire::CrossReferenceKind::CROSS_REFERENCE_KIND_CALL) => CrossReferenceKind::Call,
            Some(wire::CrossReferenceKind::CROSS_REFERENCE_KIND_JUMP) => CrossReferenceKind::Jump,
            Some(wire::CrossReferenceKind::CROSS_REFERENCE_KIND_DATA) => CrossReferenceKind::Data,
            Some(wire::CrossReferenceKind::CROSS_REFERENCE_KIND_UNSPECIFIED) | None => {
                return Err(InputValidation::enumeration("reference.kind"));
            }
        };
        let membership = match assertion.membership.as_known() {
            Some(wire::ReferenceMembership::REFERENCE_MEMBERSHIP_INCLUDED) => Membership::Included,
            Some(wire::ReferenceMembership::REFERENCE_MEMBERSHIP_EXCLUDED) => Membership::Excluded,
            Some(wire::ReferenceMembership::REFERENCE_MEMBERSHIP_UNSPECIFIED) | None => {
                return Err(InputValidation::enumeration("reference.membership"));
            }
        };
        Ok(ReferenceAssertion::builder()
            .reference(
                CrossReference::builder()
                    .target(Self::address(&assertion.target)?)
                    .kind(kind)
                    .build(),
            )
            .membership(membership)
            .build())
    }
}

#[cfg(test)]
mod tests {
    use super::ClaimInputMapping;
    use connectrpc::ErrorCode;

    #[test]
    fn identities_require_exact_canonical_digests_and_keep_the_typed_source() {
        let valid = "ab".repeat(32);
        assert_eq!(
            ClaimInputMapping::identity(&valid).unwrap().to_string(),
            valid
        );
        for invalid in [
            String::new(),
            "AB".repeat(32),
            "gg".repeat(32),
            "ab".repeat(31),
            "ab".repeat(33),
        ] {
            let error = ClaimInputMapping::identity(&invalid).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidArgument);
            assert!(std::error::Error::source(&error).is_some());
        }
    }
}
