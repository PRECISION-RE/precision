// TODO: complete caller/protocol/hash frame and retained diagnostic admission.
mod claim;
mod claim_facts;
mod claim_fields;
mod claim_keys;
mod content;
mod content_facts;
mod content_fields;
mod decision_facts;
mod decision_fields;
mod dependencies;
mod error;
mod field;
mod identity;
mod native_sequence;
mod native_value;
mod normalized_content;
mod value_scope;

use std::ops::ControlFlow;

use precision_wire_model::{ProjectionError, SourceContext, checked_workspace_size};

pub(super) use claim::{
    validate_stored_claim_identity, validate_stored_claim_source, with_claim_source,
};
pub(super) use claim_facts::with_claim_facts;
pub(super) use claim_keys::read_claim_keys;
pub use content::StoredClaimIdentityInputs;
pub(super) use content::{
    read_proved_native_identity_using, read_stored_identity_inputs,
    read_stored_identity_inputs_after_declaration, read_stored_identity_inputs_for_declared_fields,
    read_stored_name_identity_inputs, read_stored_native_identity_inputs,
    stored_name_identity_workspace, stored_native_identity_workspace, with_content_source,
};
pub(super) use content_facts::DeclaredFields;
#[doc(hidden)]
pub use error::ContentProjectionError;
pub use identity::{StoredClaimIdentityText, StoredClaimTextLeaf, StoredTextReplayFailure};
pub(super) use identity::{
    identity_from_plain_native, proved_native_identity_workspace,
    proved_plain_native_identity_workspace,
};
pub use native_sequence::StoredNativeSequence;
pub use native_value::StoredNativeValue;

/// Keeps one content operation and its typed reply under the original synchronous account.
fn with_content_scratch<T, Failure, Read>(
    context: &SourceContext<'_>,
    bytes: u64,
    read: Read,
) -> Result<ControlFlow<(), T>, Failure>
where
    Failure: From<ContentProjectionError>,
    Read: FnOnce() -> Result<ControlFlow<(), T>, Failure>,
{
    with_content_scratch_in(context, bytes, 0, read)
}

/// Uses the original hash operation's idle typed reply before publishing its own reply.
fn with_content_scratch_in<T, Failure, Read>(
    context: &SourceContext<'_>,
    bytes: u64,
    pending_reply: usize,
    read: Read,
) -> Result<ControlFlow<(), T>, Failure>
where
    Failure: From<ContentProjectionError>,
    Read: FnOnce() -> Result<ControlFlow<(), T>, Failure>,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(ContentProjectionError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = checked_workspace_size(
        bytes,
        &[
            size_of::<Option<Read>>(),
            size_of::<Option<Result<ControlFlow<(), T>, Failure>>>().saturating_sub(pending_reply),
            size_of::<bool>(),
        ],
    )
    .map_err(ContentProjectionError::from)?;
    let outcome = context.with_local_scratch(bytes, read, |source| {
        Failure::from(match source {
            ProjectionError::Scratch(source) => ContentProjectionError::Scratch(source),
            source => ContentProjectionError::Projection(source),
        })
    })?;
    Ok(outcome.continue_value().unwrap_or(ControlFlow::Break(())))
}

#[cfg(test)]
mod tests;
