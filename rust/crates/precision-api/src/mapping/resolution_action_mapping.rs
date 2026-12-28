use precision_claims::ConflictResolutionAction;
use precision_contract::precision::annotation::v1 as wire;

use super::{ClaimMapping, PolicyMapping};

/// Complete historical actions using the shared retained claim and policy owners.
pub(super) struct ResolutionActionMapping;
impl ResolutionActionMapping {
    pub(super) fn action(action: &ConflictResolutionAction) -> wire::ConflictResolutionAction {
        use wire::conflict_resolution_action::Action;
        let action = match action {
            ConflictResolutionAction::Claims { claims } => {
                Action::from(wire::ConflictResolutionClaims {
                    claims: claims.iter().map(ClaimMapping::claim).collect(),
                    ..Default::default()
                })
            }
            ConflictResolutionAction::Policy { decision } => {
                Action::from(PolicyMapping::override_record(decision))
            }
        };
        wire::ConflictResolutionAction {
            action: Some(action),
            ..Default::default()
        }
    }
}
