mod attribution;
mod attribution_replay;
mod content;
mod convention;
mod data_type;
mod elements;
mod integer;
mod integer_error;
mod member_replay;
mod plain_native;
mod stored_text;
mod text;
mod value;

use std::ops::ControlFlow;

use precision_wire_model::SourceContext;

use super::{error::ContentProjectionError, with_content_scratch};

pub(super) use content::identity_from_proved_text;
pub(in crate::claims) use content::proved_native_identity_workspace;
pub(super) use content::{IdentityAnchor, IdentityFacts, ValueIdentity, identity_after_validation};
pub(in crate::claims) use plain_native::{
    identity_from_plain_native, proved_plain_native_identity_workspace,
};
pub use stored_text::{StoredClaimIdentityText, StoredClaimTextLeaf, StoredTextReplayFailure};

fn with_identity_scratch<T>(
    context: &SourceContext<'_>,
    bytes: u64,
    read: impl FnOnce() -> Result<ControlFlow<(), T>, ContentProjectionError>,
) -> Result<ControlFlow<(), T>, ContentProjectionError> {
    with_content_scratch(context, bytes, read)
}

pub(super) fn in_admitted_identity_scratch<
    T,
    Failure: From<precision_wire_model::ProjectionError>,
>(
    read: impl FnOnce() -> Result<ControlFlow<(), T>, Failure>,
) -> Result<ControlFlow<(), T>, Failure> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let result = read()?;
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(result)
}
