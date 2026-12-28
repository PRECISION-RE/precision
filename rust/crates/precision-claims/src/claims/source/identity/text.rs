use std::ops::ControlFlow;

use precision_wire_model::{
    ProjectionError, ProjectionVisitError, SourceContext, SourceNode, SourceShape,
    SourceShapeError, TypedFailureBoundaryError, TypedFailureCapture, WireText,
    checked_workspace_size, projection_checkpoint, with_typed_failure_scope,
};

use super::super::{error::ContentProjectionError, field::with_field_result};
use super::{StoredClaimIdentityText, StoredClaimTextLeaf};
use crate::claims::{error::IdentityTextError, identity_text::CHARACTER_IDENTITY_BYTES};

/// Consumes validated decoded text within its original source field scope.
pub(super) fn with_text(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    field: &'static str,
    position: usize,
    mut consume: impl FnMut(WireText<'_>) -> Result<ControlFlow<()>, ContentProjectionError>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    with_field_result(context, source, field, position, |node| {
        consume_text_node(node, &mut consume)
    })
}

/// Consumes decoded text without returning a source payload borrow.
pub(super) fn consume_text_node(
    source: SourceNode<'_>,
    consume: &mut impl FnMut(WireText<'_>) -> Result<ControlFlow<()>, ContentProjectionError>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    let SourceNode::Text(text) = source else {
        return Err(SourceShapeError::Mismatch {
            expected: SourceShape::Text,
            found: source.shape(),
        }
        .into());
    };
    consume(text)
}

/// Admits character hashing only while the decoded character state is live.
pub(super) fn hash_text<'text>(
    context: &SourceContext<'_>,
    field: &'static str,
    text: WireText<'text>,
    consume: impl FnOnce(WireText<'text>) -> Result<ControlFlow<()>, IdentityTextError>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    hash_with_failure(
        context,
        move || field,
        matches!(text, WireText::Characters(_)),
        || consume(text),
    )
}

/// Hashes a known attribution literal while the original provider admits its delivery.
pub(super) fn hash_attribution_literal(
    context: &SourceContext<'_>,
    field: precision_attribution::AttributionField,
    value: &'static str,
    hasher: &mut crate::claims::IdHasher,
    available_reply: usize,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // A fixed UTF-8 literal cannot fail during character traversal. The
    // original local admission still checks before and after the hash update.
    let append = move || {
        let Ok(ControlFlow::Continue(())) = hasher.attribution_entry_from(field, value);
        Ok(ControlFlow::Continue(()))
    };
    let reply = size_of::<Option<Result<ControlFlow<()>, ProjectionError>>>().max(size_of::<
        Result<ControlFlow<(), ControlFlow<()>>, ProjectionError>,
    >());
    // The ordered attribution loop can lend its empty error destination.
    let reply = reply.saturating_sub(available_reply);
    let bytes = checked_workspace_size(
        0,
        &[
            size_of_val(&append),
            size_of::<&SourceContext<'_>>(),
            context.local_scratch_guard_bytes(),
            reply,
            if available_reply == 0 {
                0
            } else {
                size_of::<usize>()
            },
        ],
    )?;
    let outcome = context
        .with_local_scratch(bytes, append, std::convert::identity)
        .map_err(original_admission_refusal)?;
    Ok(outcome.continue_value().unwrap_or(ControlFlow::Break(())))
}

/// Retained delivery state for one proved text leaf.
pub(super) const fn proved_text_workspace() -> usize {
    size_of::<(
        &SourceContext<'_>,
        &dyn StoredClaimIdentityText<'_>,
        StoredClaimTextLeaf,
        &'static str,
    )>() + size_of::<&mut dyn FnMut(WireText<'_>) -> Result<ControlFlow<()>, ContentProjectionError>>(
    ) + size_of::<Result<ControlFlow<()>, ContentProjectionError>>()
        + size_of::<(&mut crate::claims::IdHasher, crate::NameRole)>()
}

/// Hashes a text leaf lent by the same immutable declaration.
pub(super) fn hash_proved_text(
    context: &SourceContext<'_>,
    source: &dyn StoredClaimIdentityText<'_>,
    field: StoredClaimTextLeaf,
    label: &'static str,
    mut consume: impl FnMut(WireText<'_>) -> Result<ControlFlow<()>, IdentityTextError>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    type IdentityResult = Result<ControlFlow<()>, IdentityTextError>;
    // The consumer's reply receives the traversal verdict after the
    // character counters and intermediate checked result have retired.
    let hashing = CHARACTER_IDENTITY_BYTES.max(size_of::<IdentityResult>() as u64);
    // The provider preserves the first cause while lending the original
    // decoded characters under this additional workspace.
    let replayed = source
        .visit_leaf(context, field, hashing, &mut |text| {
            consume(text).map_err(|source| ProjectionVisitError::Visitor { source })
        })
        .map_err(|failure| match failure {
            ProjectionVisitError::Projection { source } => ContentProjectionError::from(source),
            ProjectionVisitError::Visitor { source } => ContentProjectionError::IdentityText {
                field: label,
                source,
            },
        })?;
    match replayed {
        ControlFlow::Continue(false) => Err(ContentProjectionError::UnreportedTypedFailure),
        ControlFlow::Continue(true) => Ok(ControlFlow::Continue(())),
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
    }
}

/// Two sequential text fields share one admitted character-processing frame.
pub(super) fn hash_text_pair<'text>(
    context: &SourceContext<'_>,
    field: &'static str,
    first: WireText<'text>,
    second: WireText<'text>,
    consume: impl FnOnce(WireText<'text>, WireText<'text>) -> Result<ControlFlow<()>, IdentityTextError>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    let characters =
        matches!(first, WireText::Characters(_)) || matches!(second, WireText::Characters(_));
    hash_with_failure(
        context,
        move || field,
        characters,
        || consume(first, second),
    )
}

fn hash_with_failure(
    context: &SourceContext<'_>,
    field: impl FnOnce() -> &'static str,
    characters: bool,
    consume: impl FnOnce() -> Result<ControlFlow<()>, IdentityTextError>,
) -> Result<ControlFlow<()>, ContentProjectionError> {
    type IdentityResult = Result<ControlFlow<()>, IdentityTextError>;
    type Outcome = Result<ControlFlow<()>, ContentProjectionError>;
    if projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let character_bytes = if characters {
        CHARACTER_IDENTITY_BYTES
    } else {
        0
    };
    let hashing = checked_workspace_size(
        character_bytes,
        &[size_of_val(&consume), size_of::<IdentityResult>()],
    )?;
    // Keep the candidate alongside the checkpoint that selects its cause.
    // The selected verdict then moves through the local and outer replies.
    let selection = size_of::<IdentityResult>() + size_of::<Result<bool, ProjectionError>>();
    let reply = size_of::<Outcome>()
        .max(size_of::<
            Result<ControlFlow<()>, TypedFailureBoundaryError<ContentProjectionError>>,
        >())
        .max(size_of::<
            Result<ControlFlow<(), ControlFlow<()>>, ContentProjectionError>,
        >());
    let bytes = checked_workspace_size(
        hashing.max(selection.max(reply) as u64),
        &[
            size_of::<TypedFailureCapture>(),
            context.local_scratch_guard_bytes(),
            size_of::<&SourceContext<'_>>(),
            size_of_val(&field),
        ],
    )?;
    with_typed_failure_scope(|capture| {
        let hashed = context.with_local_scratch(
            bytes,
            || match consume() {
                Ok(result) => Ok(result),
                Err(source) if capture.capture()? => Err(ContentProjectionError::IdentityText {
                    field: field(),
                    source,
                }),
                Err(_) => Ok(ControlFlow::Break(())),
            },
            original_admission_refusal,
        )?;
        Ok(match hashed {
            ControlFlow::Continue(result) => result,
            ControlFlow::Break(()) => ControlFlow::Break(()),
        })
    })
    .map_err(|error| match error {
        TypedFailureBoundaryError::Operation(source) => source,
        TypedFailureBoundaryError::Unreported => ContentProjectionError::UnreportedTypedFailure,
    })
}

fn original_admission_refusal(source: ProjectionError) -> ContentProjectionError {
    match source {
        ProjectionError::Scratch(source) => ContentProjectionError::Scratch(source),
        source => ContentProjectionError::Projection(source),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::ScratchLedger;

    #[test]
    fn fixed_text_failure_keeps_its_original_type_and_live_sibling() {
        let ledger = ScratchLedger::default();
        let context = SourceContext::charged(&ledger);
        let sibling = context.reserve(32, 1).unwrap();
        let failure = hash_text(&context, "producer", WireText::Utf8("test"), |_| {
            Err(IdentityTextError::LengthMismatch {
                declared_bytes: 4,
                actual_bytes: 3,
            })
        })
        .unwrap_err();
        assert_eq!(
            failure.classify(),
            precision_wire_model::SourceFailureClass::Unknown
        );
        assert!(matches!(
            &failure,
            ContentProjectionError::IdentityText {
                field: "producer",
                ..
            }
        ));
        assert!(matches!(
            std::error::Error::source(&failure)
                .and_then(|cause| cause.downcast_ref::<IdentityTextError>()),
            Some(IdentityTextError::LengthMismatch {
                declared_bytes: 4,
                actual_bytes: 3
            })
        ));
        assert_eq!(ledger.retained(), 32);
        drop(sibling);
        assert_eq!(ledger.retained(), 0);
    }
}
