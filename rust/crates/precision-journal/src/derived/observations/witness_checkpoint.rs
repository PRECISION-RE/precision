use std::cell::RefCell;
use std::ops::ControlFlow;

use precision_pass_host::PassContext;
use precision_wire_model::TypedFailureCapture;

/// Original checkpoint and first typed refusal during borrowed witness traversal.
#[derive(Debug)]
pub(super) struct WitnessCheckpoint<'a> {
    pub(super) context: &'a PassContext,
    pub(super) capture: &'a TypedFailureCapture,
    pub(super) stopped: RefCell<Option<crate::JournalError>>,
}

impl WitnessCheckpoint<'_> {
    pub(super) fn check(&self) -> ControlFlow<()> {
        if self.stopped.borrow().is_some() {
            return ControlFlow::Break(());
        }
        match super::projection_entry() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(cause) => {
                *self.stopped.borrow_mut() = Some(cause);
                return ControlFlow::Break(());
            }
        }
        if let Err(cause) = self.context.checkpoint() {
            match self.capture.capture() {
                Ok(true) => {
                    *self.stopped.borrow_mut() = Some(crate::DerivedError::from(cause).into());
                }
                Ok(false) => {}
                Err(source) => {
                    *self.stopped.borrow_mut() = Some(crate::DerivedError::from(source).into());
                }
            }
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }
}
