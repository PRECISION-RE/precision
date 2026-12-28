use std::{error::Error, ops::ControlFlow};

use super::state::VisitationState;
use crate::traversal::root_scope::{RootScope, record_fault};
use crate::{
    Projection, ProjectionError, ProjectionVisitError, RepresentedMemberVisitor, ScratchGrant,
    SourceContext, TypedFailureCapture, WireObject, WireText, WireValue,
};

pub(crate) fn visit_local_represented_members<Domain, Consumer>(
    context: &SourceContext<'_>,
    object: &dyn WireObject,
    consumer: &mut Consumer,
) -> Result<Projection, ProjectionVisitError<Domain>>
where
    Domain: Error + 'static,
    Consumer: FnMut(WireText<'_>, &dyn WireValue) -> Result<ControlFlow<()>, Domain>,
{
    type ConsumerCall<Domain> = Result<ControlFlow<()>, Domain>;
    type Outcome<Domain> = Result<Projection, ProjectionVisitError<Domain>>;
    let _scope = RootScope::enter();
    let projection = |source: ProjectionError| ProjectionVisitError::Projection {
        source: record_fault(source),
    };
    let bytes = crate::checked_workspace_size(
        0,
        &[
            size_of::<Option<TypedFailureCapture>>(),
            size_of::<VisitationState<'_, Domain>>(),
            size_of::<&dyn WireObject>(),
            size_of::<(
                &VisitationState<'_, Domain>,
                &SourceContext<'_>,
                &mut Consumer,
            )>(),
            size_of::<(&mut Consumer, WireText<'_>, &dyn WireValue)>(),
            size_of::<&mut RepresentedMemberVisitor<'_>>(),
            size_of::<&mut dyn FnMut() -> ConsumerCall<Domain>>(),
            size_of::<ConsumerCall<Domain>>(),
            size_of::<ControlFlow<()>>(),
            size_of::<Result<Option<ControlFlow<()>>, ProjectionError>>(),
            size_of::<Option<Outcome<Domain>>>(),
            size_of::<Result<ControlFlow<(), Projection>, ProjectionVisitError<Domain>>>(),
            size_of::<Outcome<Domain>>(),
            size_of::<ScratchGrant<'_>>(),
        ],
    )
    .map_err(projection)?;
    let mut capture = None;
    let visited = context.with_local_scratch(
        bytes,
        || {
            if context
                .require_local_source_checkpoint()
                .map_err(projection)?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            let capture = capture.insert(TypedFailureCapture::new());
            let state = VisitationState::with_capture(capture);
            let produced = object.visit_represented_members(&mut |name, value| {
                state.deliver_local(context, &mut || consumer(name, value))
            });
            state.finish(produced)
        },
        projection,
    )?;
    Ok(visited.continue_value().unwrap_or(Projection::Stopped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MemberVisitor, ReleaseToken, ScratchAccount, ScratchRefusal, SourceScratchReceipt,
    };
    use std::{cell::Cell, convert::Infallible};

    #[derive(Debug, Default)]
    struct StopAfterAdmission(Cell<bool>);

    impl ScratchAccount for StopAfterAdmission {
        fn reserve(&self, _: u64, _: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            panic!("a local traversal should not request a raw receipt")
        }

        fn release(&self, _: ReleaseToken, _: u64, _: u64) {
            panic!("a local traversal has no raw receipt to release")
        }

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            panic!("the local traversal uses a single frame")
        }

        fn local_source_checkpoint(&self) -> Option<ControlFlow<()>> {
            Some(if self.0.get() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            })
        }

        fn with_local_scratch(
            &self,
            _: u64,
            resume: &mut dyn FnMut(),
        ) -> Result<(), ScratchRefusal> {
            self.0.set(true);
            resume();
            Ok(())
        }
    }

    #[test]
    fn local_stop_during_admission_precedes_the_member_producer() {
        #[derive(Debug)]
        struct Object;

        impl WireObject for Object {
            fn visit_members(&self, _: &mut MemberVisitor<'_>) -> ControlFlow<()> {
                panic!("the stopped account cannot enter a member producer")
            }
        }

        let account = StopAfterAdmission::default();
        let context = SourceContext::charged(&account);
        let result = crate::try_visit_represented_members_in(&context, &Object, &mut |_, _| {
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        });
        assert_eq!(result.unwrap(), Projection::Stopped);
        assert!(account.0.get());
    }
}
