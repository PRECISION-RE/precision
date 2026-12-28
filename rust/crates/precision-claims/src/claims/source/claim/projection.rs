use std::{cell::RefCell, ops::ControlFlow};

use precision_wire_model::{
    ModelOperation, ModelVisitor, Projection, ProjectionError, ScratchRefusal, SourceModel,
    SourceNode, TypedFailureCapture,
};

use crate::ClaimId;

use super::{
    ClaimSourceError, ClaimWire, ContentProjectionError, content_identity_from_stored_fields,
    validate_identity, validate_identity_inner,
};

type WireFailure = <ClaimWire as SourceModel>::Error;

pub(super) fn validate_stored(
    operation: &ModelOperation<'_, '_, '_, ClaimSourceError>,
    source: SourceNode<'_>,
) -> Result<Projection, ClaimSourceError> {
    // The declaration's occurrences and view are released before identity replay.
    if !matches!(
        validate_declaration(operation, source)?,
        ControlFlow::Continue(Projection::Completed)
    ) {
        return Ok(Projection::Stopped);
    }
    validate_stored_identity(operation, source)
}

fn validate_stored_identity(
    operation: &ModelOperation<'_, '_, '_, ClaimSourceError>,
    source: SourceNode<'_>,
) -> Result<Projection, ClaimSourceError> {
    let context = operation.context();
    if context.checkpoint().map_err(projection_failure)?.is_break() {
        return Ok(Projection::Stopped);
    }
    let bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Option<TypedFailureCapture>>(),
                size_of::<&TypedFailureCapture>(),
                size_of::<&precision_wire_model::SourceContext<'_>>(),
                size_of::<SourceNode<'_>>(),
                size_of::<super::DeriveContentIdentity>(),
                size_of::<(ClaimId, ClaimId)>(),
                size_of::<Result<ControlFlow<(), ClaimId>, ContentProjectionError>>(),
                size_of::<Result<ControlFlow<()>, ClaimSourceError>>(),
                size_of::<Result<ControlFlow<()>, ClaimSourceError>>(),
                size_of::<Result<ControlFlow<()>, ClaimSourceError>>(),
                size_of::<Result<ControlFlow<()>, ClaimSourceError>>(),
            ],
        )
    }
    .map_err(projection_failure)?;
    let outcome = operation.with_local_construction(
        bytes,
        |capture| match validate_identity_inner(
            context,
            source,
            content_identity_from_stored_fields,
        ) {
            Ok(outcome) => Ok(outcome),
            Err(source) => select(capture, source).map(|_| ControlFlow::Break(())),
        },
        projection_failure,
        unreported_failure,
    )?;
    Ok(outcome.into())
}

fn validate_declaration(
    operation: &ModelOperation<'_, '_, '_, ClaimSourceError>,
    source: SourceNode<'_>,
) -> Result<ControlFlow<(), Projection>, ClaimSourceError> {
    let bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Option<TypedFailureCapture>>(),
                size_of::<&ModelOperation<'_, '_, '_, ClaimSourceError>>(),
                size_of::<SourceNode<'_>>(),
                size_of::<&mut ModelVisitor<'_>>(),
                size_of::<ModelOperation<'_, '_, '_, WireFailure>>(),
                size_of::<RefCell<Option<fn(WireFailure) -> ClaimSourceError>>>(),
                size_of::<&dyn Fn(&mut dyn FnMut() -> WireFailure)>(),
                size_of::<Result<Projection, WireFailure>>(),
                size_of::<Result<ControlFlow<(), Projection>, WireFailure>>(),
                size_of::<Result<ControlFlow<(), Projection>, ClaimSourceError>>(),
                size_of::<Result<ControlFlow<(), Projection>, ClaimSourceError>>(),
            ],
        )
    }
    .map_err(projection_failure)?;
    operation.with_local_construction(
        bytes,
        |_| {
            operation.with_child(ClaimSourceError::Wire, |child| {
                ClaimWire::with_source(child, source, &mut |_| ControlFlow::Continue(()))
                    .map(ControlFlow::Continue)
            })
        },
        projection_failure,
        unreported_failure,
    )
}

pub(super) fn unreported_failure() -> ClaimSourceError {
    projection_failure(ProjectionError::UnreportedTypedFailure)
}

pub(super) fn project(
    operation: &ModelOperation<'_, '_, '_, ClaimSourceError>,
    source: SourceNode<'_>,
    visitor: &mut ModelVisitor<'_>,
) -> Result<Projection, ClaimSourceError> {
    let bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<RefCell<Option<ClaimSourceError>>>(),
                size_of::<Option<TypedFailureCapture>>(),
                size_of::<&ModelOperation<'_, '_, '_, ClaimSourceError>>(),
                size_of::<SourceNode<'_>>(),
                size_of::<&mut ModelVisitor<'_>>(),
                size_of::<&mut dyn FnMut() -> ControlFlow<()>>(),
                size_of::<&precision_wire_model::SourceContext<'_>>(),
                size_of::<&TypedFailureCapture>(),
                size_of::<&RefCell<Option<ClaimSourceError>>>(),
                size_of::<ModelOperation<'_, '_, '_, WireFailure>>(),
                size_of::<RefCell<Option<fn(WireFailure) -> ClaimSourceError>>>(),
                size_of::<&dyn Fn(&mut dyn FnMut() -> WireFailure)>(),
                size_of::<Result<Projection, WireFailure>>(),
                size_of::<Result<ControlFlow<(), Projection>, WireFailure>>(),
                size_of::<Result<ControlFlow<(), Projection>, ClaimSourceError>>(),
                size_of::<Result<ControlFlow<(), Projection>, ClaimSourceError>>(),
                size_of::<Result<ControlFlow<()>, ClaimSourceError>>(),
                size_of::<Result<(), ScratchRefusal>>(),
            ],
        )
    }
    .map_err(projection_failure)?;

    let result = operation.with_local_construction(
        bytes,
        |capture| {
            let failure = RefCell::new(None);
            let context = operation.context();
            // The wire declaration checks all fields before deriving identity and before preparing
            // the wire view for emission. Both operations report through the original model entrance.
            let mut validate = || match validate_identity(context, source) {
                Ok(flow) => flow,
                Err(source) => {
                    capture.retain_failure(&failure, || source, projection_failure);
                    ControlFlow::Break(())
                }
            };
            let projected = operation.with_child(ClaimSourceError::Wire, |child| {
                ClaimWire::with_source_before_delivery(child, source, Some(&mut validate), visitor)
                    .map(ControlFlow::Continue)
            });
            match failure.into_inner() {
                Some(source) => Err(source),
                None => projected,
            }
        },
        projection_failure,
        unreported_failure,
    )?;
    Ok(match result {
        ControlFlow::Continue(projection) => projection,
        ControlFlow::Break(()) => Projection::Stopped,
    })
}

pub(super) fn projection_failure(source: ProjectionError) -> ClaimSourceError {
    match source {
        ProjectionError::Scratch(source) => ContentProjectionError::from(source).into(),
        source => ContentProjectionError::from(source).into(),
    }
}

pub(super) fn select(
    capture: &TypedFailureCapture,
    source: ClaimSourceError,
) -> Result<Projection, ClaimSourceError> {
    match precision_wire_model::model_projection_checkpoint::<<ClaimWire as SourceModel>::Error>() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
        Err(source) => return Err(ClaimSourceError::Model(source)),
    }
    match capture.capture() {
        Ok(true) => Err(source),
        Ok(false) => Ok(Projection::Stopped),
        Err(source) => Err(ContentProjectionError::from(source).into()),
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, ops::ControlFlow};

    use precision_wire_model::{
        ReleaseToken, ScratchAccount, ScratchRefusal, SourceContext, SourceNode,
        SourceScratchReceipt,
    };

    use super::{ClaimSourceError, ContentProjectionError, Projection};

    #[derive(Debug, bon::Builder)]
    struct Account {
        #[builder(default)]
        deny: Cell<bool>,
        #[builder(default)]
        attempts: Cell<usize>,
        #[builder(default)]
        retained: Cell<u64>,
    }

    impl ScratchAccount for Account {
        fn reserve(&self, count: u64, size: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            self.attempts.set(self.attempts.get() + 1);
            if self.deny.get() {
                return Err(ScratchRefusal);
            }
            let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
            self.retained.set(
                self.retained
                    .get()
                    .checked_add(bytes)
                    .ok_or(ScratchRefusal)?,
            );
            Ok(SourceScratchReceipt::raw())
        }
        fn release(&self, _: ReleaseToken, count: u64, size: u64) {
            self.retained.set(
                self.retained
                    .get()
                    .checked_sub(count.checked_mul(size).unwrap())
                    .unwrap(),
            );
        }
        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }

    #[test]
    fn frame_refusal_keeps_sibling_and_allows_a_later_model_attempt() {
        let account = Account::builder().build();
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        account.deny.set(true);
        let outcome = super::project(
            &precision_wire_model::ModelOperation::raw(&context),
            SourceNode::Null,
            &mut |_| panic!("claim visitor after refusal"),
        );
        assert!(matches!(
            outcome,
            Err(ClaimSourceError::Projection(
                ContentProjectionError::Scratch(_)
            ))
        ));
        assert_eq!(account.attempts.get(), 2);
        assert_eq!(account.retained.get(), 1);
        account.deny.set(false);
        let outcome = super::project(
            &precision_wire_model::ModelOperation::raw(&context),
            SourceNode::Null,
            &mut |_| panic!("claim visitor for invalid shape"),
        );
        assert!(matches!(outcome, Err(ClaimSourceError::Wire(_))));
        assert_eq!(account.retained.get(), 1);
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
    }

    #[test]
    fn prior_typed_stop_prevents_claim_admission() {
        let account = Account::builder().build();
        let context = SourceContext::charged(&account);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let operation = precision_wire_model::ModelOperation::raw(&context);
            let outcome = super::project(&operation, SourceNode::Null, &mut |_| {
                panic!("claim visitor after stop")
            });
            assert!(matches!(outcome, Ok(Projection::Stopped)));
            assert!(matches!(
                super::validate_stored(&operation, SourceNode::Null),
                Ok(Projection::Stopped)
            ));
            assert_eq!(account.attempts.get(), 0);
            assert_eq!(account.retained.get(), 0);
            Err::<ControlFlow<()>, _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
    }
}
