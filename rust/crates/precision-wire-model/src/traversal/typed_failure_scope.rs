mod boundary;
mod boundary_error;
mod capture;
mod selected_failure;

pub use boundary::{with_typed_failure_scope, with_typed_failure_state};
pub use boundary_error::TypedFailureBoundaryError;
pub use capture::TypedFailureCapture;
pub use selected_failure::{SelectedFailure, select_failure};

use std::cell::Cell;

use super::ProjectionError;
use super::root_scope::{Located, has_pending_fault, pending_located};

thread_local! {
    static TYPED_FAILURE: Cell<bool> = const { Cell::new(false) };
}

#[derive(Debug)]
pub(crate) struct TypedFailureScope {
    owns_stop: bool,
    thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

pub(crate) enum FailureCapture {
    Claimed,
    AlreadyClaimed,
    ProtocolFault,
}

impl TypedFailureScope {
    pub(crate) fn new() -> Self {
        Self {
            owns_stop: false,
            thread: std::marker::PhantomData,
        }
    }

    pub(crate) fn capture(&mut self) -> Result<bool, ProjectionError> {
        self.capture_located().map_err(|located| located.cause)
    }

    /// Captures the first typed failure slot, or returns the pending located protocol fault.
    pub(crate) fn capture_located(&mut self) -> Result<bool, Located> {
        if let Some(located) = pending_located() {
            return Err(located);
        }
        Ok(self.claim_stop())
    }

    /// Chooses the cause before materializing its diagnostic.
    pub(crate) fn select_capture(&mut self) -> FailureCapture {
        if has_pending_fault() {
            return FailureCapture::ProtocolFault;
        }
        if self.claim_stop() {
            FailureCapture::Claimed
        } else {
            FailureCapture::AlreadyClaimed
        }
    }

    fn claim_stop(&mut self) -> bool {
        TYPED_FAILURE.with(|active| {
            if active.get() {
                return false;
            }
            active.set(true);
            self.owns_stop = true;
            true
        })
    }
}

impl Default for TypedFailureScope {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TypedFailureScope {
    fn drop(&mut self) {
        if self.owns_stop {
            TYPED_FAILURE.with(|active| active.set(false));
        }
    }
}

pub(crate) fn pending_typed_failure() -> bool {
    TYPED_FAILURE.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_typed_and_protocol_faults_keep_precedence() {
        let mut first = TypedFailureScope::new();
        assert_eq!(first.capture(), Ok(true));
        let mut later = TypedFailureScope::new();
        assert_eq!(later.capture(), Ok(false));
        drop(later);
        assert!(pending_typed_failure());
        drop(first);
        assert!(!pending_typed_failure());
        let _root = super::super::root_scope::RootScope::enter();
        super::super::root_scope::record_fault(ProjectionError::ZeroRoot);
        let mut scope = TypedFailureScope::new();
        assert_eq!(scope.capture(), Err(ProjectionError::ZeroRoot));
        assert!(!pending_typed_failure());
    }

    #[test]
    fn unwind_releases_only_the_owned_typed_stop() {
        let _ = std::panic::catch_unwind(|| {
            let mut scope = TypedFailureScope::new();
            assert_eq!(scope.capture(), Ok(true));
            panic!("exercise typed stop unwind");
        });
        assert!(!pending_typed_failure());
    }

    #[test]
    fn public_capture_cannot_turn_zero_root_into_a_neutral_stop() {
        #[derive(Debug)]
        struct InvalidProducer;
        impl crate::WireValue for InvalidProducer {
            fn visit_root(&self, _: &mut crate::NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
                let result = with_typed_failure_scope(|capture| {
                    assert_eq!(capture.capture(), Ok(true));
                    Ok::<_, std::io::Error>(())
                });
                assert!(matches!(result, Err(TypedFailureBoundaryError::Unreported)));
                std::ops::ControlFlow::Continue(())
            }
        }
        assert!(matches!(
            crate::project(&InvalidProducer, &mut |_| std::ops::ControlFlow::Continue(
                ()
            )),
            Err(ProjectionError::ZeroRoot)
        ));
    }
}
