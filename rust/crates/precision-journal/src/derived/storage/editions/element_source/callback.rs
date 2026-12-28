use std::ops::ControlFlow;

use precision_claims::Element;
use precision_wire_model::{
    ModelProjectionError, ProjectionError, SourceContext, SourceModel, SourceNode, SourceValue,
    SourceVisitor, TypedFailureCapture, construct_model_value,
};

pub(super) type ElementOutcome =
    Result<ControlFlow<(), Element>, ModelProjectionError<<Element as SourceModel>::Error>>;

#[derive(Debug)]
struct ElementRoot<'source>(SourceNode<'source>);

impl SourceValue for ElementRoot<'_> {
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        visitor(self.0)
    }
}

pub(super) fn construct<'call>(
    (projected, protocol, capture): (
        &'call mut Option<ElementOutcome>,
        &'call mut Option<ProjectionError>,
        &'call TypedFailureCapture,
    ),
) -> impl FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()> + 'call {
    move |context, source| {
        match precision_wire_model::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => {
                *protocol = Some(source);
                return ControlFlow::Break(());
            }
        }
        match construct_model_value::<Element, _>(context, &ElementRoot(source)) {
            Ok(ControlFlow::Continue(value)) => {
                *projected = Some(Ok(ControlFlow::Continue(value)));
                ControlFlow::Continue(())
            }
            Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
            Err(source) => {
                match capture.capture() {
                    Ok(true) => *projected = Some(Err(source)),
                    Ok(false) => {}
                    Err(prior) => *protocol = Some(prior),
                }
                ControlFlow::Break(())
            }
        }
    }
}

pub(super) fn workspace_bytes<
    A: precision_resource_bounds::ResourceAdmission + ?Sized,
    State,
    Callback,
    Constructor,
>(
    _: Constructor,
) -> Result<(u64, u64), ProjectionError>
where
    Constructor: FnOnce(State) -> Callback,
{
    let construction = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<State>(),
            size_of::<State>(),
            size_of::<Constructor>(),
            size_of::<fn(State) -> Callback>(),
            size_of::<Callback>(),
            size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>(),
            size_of::<Result<precision_resource_bounds::MemoryReservation<'_, '_, A>, A::Error>>(),
        ],
    )?;
    let resident = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<Callback>(),
            size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>(),
            size_of::<SourceNode<'_>>(),
            size_of::<ElementRoot<'_>>(),
            size_of::<&ElementRoot<'_>>(),
            size_of::<&SourceContext<'_>>(),
            size_of::<ControlFlow<()>>(),
            size_of::<ElementOutcome>(),
        ],
    )?;
    Ok((construction, resident))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_element_claims_its_original_cause_before_callback_return() {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let account = precision_fixtures::SourceScratchAccount::new(u64::MAX);
            let context = SourceContext::charged(&account);
            let mut projected = None;
            let mut protocol = None;
            let constructor: fn(_) -> _ = construct;
            let mut callback = constructor((&mut projected, &mut protocol, capture));
            assert!(callback(&context, SourceNode::Null).is_break());
            drop(callback);
            assert!(matches!(
                projected.as_ref(),
                Some(Err(ModelProjectionError::Domain { .. }))
            ));
            assert!(protocol.is_none());
            assert!(
                precision_wire_model::projection_checkpoint()
                    .unwrap()
                    .is_break()
            );
            Err::<(), _>(std::io::Error::other("retained element failure"))
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(
                _
            ))
        ));
    }
}
