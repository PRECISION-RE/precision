use connectrpc::ConnectError;
use precision_contract::precision::annotation::v1 as wire;
use precision_operations::ConflictResolutionChoice;
use precision_resource_bounds::ResourceBounds;

use super::{ClaimInputMapping, PolicyInputMapping};
use crate::RequestValidation;
use crate::mapping::{ElementMapping, input_validation::InputValidation};

/// Typed human action admission without client-supplied provenance or causal scope.
#[derive(Debug, Clone, Copy)]
pub struct ConflictResolutionInputMapping;
impl ConflictResolutionInputMapping {
    /// Validated choice with raw collection admission before canonical domain construction.
    ///
    /// # Errors
    /// `InvalidArgument` for malformed choices; `ResourceExhausted` for entry budgets.
    pub fn choice(
        request: &wire::ResolveConflictRequest,
        bounds: &ResourceBounds,
    ) -> Result<ConflictResolutionChoice, ConnectError> {
        use wire::resolve_conflict_request::Action;
        RequestValidation::check(request)?;
        Ok(
            match request
                .action
                .as_ref()
                .ok_or_else(|| InputValidation::missing("action"))?
            {
                Action::PickClaim(identity) => ConflictResolutionChoice::PickClaim {
                    claim: ClaimInputMapping::identity(identity)?,
                },
                Action::EnteredValue(decision) => ConflictResolutionChoice::EnterValue {
                    element: ElementMapping::subject(&decision.subject)?,
                    value: ClaimInputMapping::value(&decision.value, bounds)?,
                },
                Action::KeepAliases(selection) => {
                    InputValidation::entries(selection.claim_ids.len(), bounds)?;
                    ConflictResolutionChoice::KeepAliases {
                        claims: selection
                            .claim_ids
                            .iter()
                            .map(|identity| ClaimInputMapping::identity(identity))
                            .collect::<Result<_, _>>()?,
                    }
                }
                Action::Policy(policy) => ConflictResolutionChoice::Policy {
                    policy: PolicyInputMapping::policy(policy, bounds)?,
                },
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::ConflictResolutionInputMapping;
    use connectrpc::ErrorCode;
    use precision_contract::precision::annotation::v1 as wire;
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn raw_alias_duplicates_consume_the_configured_entry_budget() {
        let request: wire::ResolveConflictRequest = serde_json::from_value(serde_json::json!({
            "conflictId": "ab".repeat(32), "expectedRevision": "cd".repeat(32),
            "keepAliases": {"claimIds": ["ef".repeat(32), "ef".repeat(32)]}
        }))
        .unwrap();
        let refused = ResourceBounds::builder().entry_count(1).build();
        let error = ConflictResolutionInputMapping::choice(&request, &refused).unwrap_err();
        assert_eq!(error.code, ErrorCode::ResourceExhausted);
        assert!(std::error::Error::source(&error).is_some());
        let allowed = ResourceBounds::builder().entry_count(2).build();
        let precision_operations::ConflictResolutionChoice::KeepAliases { claims } =
            ConflictResolutionInputMapping::choice(&request, &allowed).unwrap()
        else {
            panic!("the typed alias choice stays intact before action canonicalization");
        };
        assert_eq!(claims.len(), 2);
    }
}
