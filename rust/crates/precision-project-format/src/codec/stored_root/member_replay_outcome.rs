use precision_wire_model::Projection;

use super::ModelSourceError;

/// Outcome of replaying one selected member: `None` where the member is absent.
pub(super) type MemberReplayOutcome<Admission, Domain, Visitor, Checkpoint> =
    Result<Option<Projection>, ModelSourceError<Admission, Domain, Visitor, Checkpoint>>;
