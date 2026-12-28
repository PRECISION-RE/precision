#![expect(
    clippy::similar_names,
    reason = "`content` names the claim content and `context` the source context"
)]

use std::ops::ControlFlow;

use precision_wire_model::{
    CollectionSourceError, ModelOperation, ModelVisitor, Projection, ScratchGrant, SourceContext,
    SourceFieldVisitError, SourceModel, SourceNode,
};

use crate::ClaimId;
use crate::claims::{
    claim::ClaimSourceError, claim_validation::validate_claim_identity, claim_wire::ClaimWire,
};

use super::{
    claim_fields,
    content::{content_identity_after_declaration, content_identity_from_stored_fields},
    error::{ContentProjectionError, FieldValueError},
    field::{
        read_field, visit_field_failure, with_prepared_content_failure, with_selected_field_result,
    },
};

mod projection;

/// Validates the complete stored declaration before checking its typed content identity.
pub(crate) fn with_claim_source(
    operation: &ModelOperation<'_, '_, '_, ClaimSourceError>,
    source: SourceNode<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ClaimSourceError> {
    projection::project(operation, source, visitor)
}

pub(crate) fn validate_stored_claim_source(
    operation: &ModelOperation<'_, '_, '_, ClaimSourceError>,
    source: SourceNode<'_>,
) -> Result<Projection, ClaimSourceError> {
    projection::validate_stored(operation, source)
}

pub(crate) fn validate_stored_claim_identity(
    operation: &ModelOperation<'_, '_, '_, ClaimSourceError>,
    content: SourceNode<'_>,
    declared: ClaimId,
    inputs: &crate::StoredClaimIdentityInputs,
    native: Option<&crate::StoredNativeValue<'_>>,
) -> Result<Projection, ClaimSourceError> {
    type ContentFailure = <crate::ClaimContent as SourceModel>::Error;
    type FieldFailure = SourceFieldVisitError<FieldValueError<ContentFailure>>;
    let context = operation.context();
    if context
        .checkpoint()
        .map_err(projection::projection_failure)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Option<precision_wire_model::TypedFailureCapture>>(),
                size_of::<(
                    &SourceContext<'_>,
                    SourceNode<'_>,
                    &crate::StoredClaimIdentityInputs,
                    ClaimId,
                )>(),
                size_of::<Option<&crate::StoredNativeValue<'_>>>(),
                size_of::<ClaimId>(),
                size_of::<Result<ControlFlow<(), ClaimId>, ContentFailure>>(),
                size_of::<Result<ControlFlow<(), ClaimId>, FieldFailure>>(),
                size_of::<Result<ControlFlow<(), ClaimId>, ContentProjectionError>>(),
                size_of::<Result<ControlFlow<()>, ClaimSourceError>>(),
                size_of::<Result<ControlFlow<()>, ClaimSourceError>>(),
            ],
        )
    }
    .map_err(projection::projection_failure)?;
    let outcome = operation.with_local_construction(
        bytes,
        |_| {
            let ControlFlow::Continue(derived) = with_prepared_content_failure(
                context,
                "content",
                |source: &FieldFailure| match source {
                    FieldFailure::Occurrences(source) => source.classify(|failure| match failure {
                        FieldValueError::Value { source, .. } => {
                            crate::ClaimContent::classify_source_failure(source)
                        }
                        FieldValueError::Repeated => {
                            precision_wire_model::SourceFailureClass::Unknown
                        }
                    }),
                    FieldFailure::Shape(_) => precision_wire_model::SourceFailureClass::Unknown,
                },
                visit_field_failure::<ContentFailure>,
                || {
                    inputs.derive(context, content, native).map_err(|source| {
                        FieldFailure::Occurrences(CollectionSourceError::Element {
                            // Content is first in the checked stored object.
                            index: 0,
                            source: FieldValueError::Value {
                                source,
                                traversal: crate::ClaimContent::visit_source_failure_diagnostics,
                            },
                        })
                    })
                },
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            validate_claim_identity(declared, derived)?;
            Ok(ControlFlow::Continue(()))
        },
        projection::projection_failure,
        projection::unreported_failure,
    )?;
    Ok(outcome.into())
}

fn validate_identity(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<()>, ClaimSourceError> {
    if precision_wire_model::projection_checkpoint()
        .map_err(ContentProjectionError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<(ClaimId, ClaimId)>(),
                size_of::<DeriveContentIdentity>(),
                size_of::<Result<ControlFlow<(), ClaimId>, ContentProjectionError>>(),
                size_of::<Result<ControlFlow<()>, ClaimSourceError>>(),
                size_of::<Result<ControlFlow<()>, ClaimSourceError>>(),
                size_of::<
                    Result<
                        ControlFlow<()>,
                        precision_wire_model::TypedFailureBoundaryError<ClaimSourceError>,
                    >,
                >(),
                size_of::<precision_wire_model::TypedFailureCapture>(),
                size_of::<(&SourceContext<'_>, SourceNode<'_>, ScratchGrant<'_>)>(),
                size_of::<(&SourceContext<'_>, SourceNode<'_>, ScratchGrant<'_>)>(),
                size_of::<
                    fn(
                        &precision_wire_model::TypedFailureCapture,
                        (&SourceContext<'_>, SourceNode<'_>, ScratchGrant<'_>),
                    ) -> Result<ControlFlow<()>, ClaimSourceError>,
                >(),
                size_of::<Result<ScratchGrant<'_>, precision_wire_model::ScratchRefusal>>(),
                size_of::<ScratchGrant<'_>>(),
            ],
        )
    }
    .map_err(ContentProjectionError::from)?;
    let memory = context.reserve(1, bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(ContentProjectionError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let memory = memory.map_err(ContentProjectionError::from)?;
    precision_wire_model::with_typed_failure_state(
        (context, source, memory),
        validate_identity_scoped,
    )
    .map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            ContentProjectionError::from(
                precision_wire_model::ProjectionError::UnreportedTypedFailure,
            )
            .into()
        }
    })
}

fn validate_identity_scoped(
    capture: &precision_wire_model::TypedFailureCapture,
    (context, source, memory): (&SourceContext<'_>, SourceNode<'_>, ScratchGrant<'_>),
) -> Result<ControlFlow<()>, ClaimSourceError> {
    let outcome = match validate_identity_inner(context, source, content_identity_after_declaration)
    {
        Ok(outcome) => Ok(outcome),
        Err(source) => match projection::select(capture, source) {
            Ok(_) => Ok(ControlFlow::Break(())),
            Err(source) => Err(source),
        },
    };
    drop(memory);
    if outcome.is_ok()
        && precision_wire_model::projection_checkpoint()
            .map_err(ContentProjectionError::from)?
            .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    outcome
}

type DeriveContentIdentity =
    fn(
        &SourceContext<'_>,
        SourceNode<'_>,
    ) -> Result<ControlFlow<(), ClaimId>, <crate::ClaimContent as SourceModel>::Error>;

fn validate_identity_inner(
    context: &SourceContext<'_>,
    source: SourceNode<'_>,
    derive_content: DeriveContentIdentity,
) -> Result<ControlFlow<()>, ClaimSourceError> {
    let ControlFlow::Continue(declared): ControlFlow<(), ClaimId> =
        read_field(context, source, claim_fields::ID, claim_fields::ID_POSITION)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(derived) = with_selected_field_result(
        context,
        source,
        claim_fields::CONTENT,
        claim_fields::CONTENT_POSITION,
        crate::ClaimContent::classify_source_failure,
        crate::ClaimContent::visit_source_failure_diagnostics,
        |content| derive_content(context, content),
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    validate_claim_identity(declared, derived)?;
    Ok(ControlFlow::Continue(()))
}
