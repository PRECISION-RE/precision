use std::cell::RefCell;
use std::ops::ControlFlow;

use super::SourceContext;
use crate::{
    NodeVisitor, ProjectionError, RepresentedMemberVisitor, RepresentedValue, ScratchGrant,
    ScratchRefusal, TypedFailureCapture, WireText,
};

/// Delivers a scoped represented provider under its original account and failure owner.
#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
pub fn visit_represented_value<E>(
    context: &SourceContext<'_>,
    name: WireText<'_>,
    capture: &TypedFailureCapture,
    failure: &RefCell<Option<E>>,
    projection_error: impl Fn(ProjectionError) -> E,
    scratch_error: impl Fn(ScratchRefusal) -> E,
    project: impl Fn(&mut NodeVisitor<'_>) -> ControlFlow<()>,
    visitor: &mut RepresentedMemberVisitor<'_>,
) -> ControlFlow<()> {
    match crate::projection_checkpoint() {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
        Err(source) => {
            capture.retain_failure(failure, || projection_error(source), &projection_error);
            return ControlFlow::Break(());
        }
    }
    // TODO: Admit provider construction and caller-owned result transfer before this entrance.
    let bytes = match crate::checked_workspace_size(
        0,
        &[
            size_of_val(&project),
            size_of_val(&projection_error),
            size_of_val(&scratch_error),
            size_of::<RepresentedValue<'_>>(),
            size_of::<WireText<'_>>(),
            size_of::<&mut RepresentedMemberVisitor<'_>>(),
            size_of::<ScratchGrant<'_>>(),
            size_of::<Result<ControlFlow<()>, ProjectionError>>(),
            size_of::<Result<ControlFlow<(), ControlFlow<()>>, ProjectionError>>(),
        ],
    ) {
        Ok(bytes) => bytes,
        Err(source) => {
            capture.retain_failure(failure, || projection_error(source), &projection_error);
            return ControlFlow::Break(());
        }
    };
    let outcome = context.with_local_scratch(
        bytes,
        || {
            let provider = RepresentedValue::new(&project);
            Ok(visitor(name, &provider))
        },
        std::convert::identity,
    );
    match outcome {
        Ok(ControlFlow::Continue(flow)) => flow,
        Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
        Err(ProjectionError::Scratch(source)) => {
            capture.retain_failure(failure, || scratch_error(source), &projection_error);
            ControlFlow::Break(())
        }
        Err(source) => {
            capture.retain_failure(failure, || projection_error(source), &projection_error);
            ControlFlow::Break(())
        }
    }
}
