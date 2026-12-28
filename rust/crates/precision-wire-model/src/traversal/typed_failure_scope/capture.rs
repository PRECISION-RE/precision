use super::{FailureCapture, TypedFailureScope};
use crate::ProjectionError;

/// A typed stop claim scoped to one fallible source operation.
#[derive(Debug)]
pub struct TypedFailureCapture(pub(super) std::cell::RefCell<TypedFailureScope>);

impl TypedFailureCapture {
    pub(crate) fn new() -> Self {
        Self(std::cell::RefCell::new(TypedFailureScope::new()))
    }

    /// Whether this scope owns the selected typed stop.
    #[must_use]
    pub fn owns_stop(&self) -> bool {
        self.0.borrow().owns_stop
    }

    /// Retains a concrete failure only when this scope owns the first stop.
    ///
    /// The failure constructor runs only for a newly claimed stop.
    /// An earlier protocol fault remains the retained cause.
    pub fn retain_failure<E>(
        &self,
        failure: &std::cell::RefCell<Option<E>>,
        error: impl FnOnce() -> E,
        projection_error: impl FnOnce(ProjectionError) -> E,
    ) {
        if failure.borrow().is_some() {
            return;
        }
        let retained = match self.capture() {
            Ok(true) => Some(error()),
            Ok(false) => None,
            Err(source) => Some(projection_error(source)),
        };
        *failure.borrow_mut() = retained;
    }

    /// Claims the first typed failure, preserving an earlier protocol or typed failure.
    ///
    /// # Errors
    /// An earlier projection fault remains authoritative.
    pub fn capture(&self) -> Result<bool, ProjectionError> {
        self.0.borrow_mut().capture()
    }

    pub(crate) fn claim_if_first(&self) -> bool {
        matches!(
            self.0.borrow_mut().select_capture(),
            FailureCapture::Claimed
        )
    }

    pub(crate) fn capture_located(&self) -> Result<bool, crate::traversal::root_scope::Located> {
        self.0.borrow_mut().capture_located()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::super::{TypedFailureBoundaryError, with_typed_failure_scope};

    #[test]
    fn original_typed_failure_is_owned_by_the_scope() {
        let failure = RefCell::new(None);
        let outcome = with_typed_failure_scope(|capture| {
            capture.retain_failure(
                &failure,
                || std::io::Error::from(std::io::ErrorKind::Interrupted),
                std::io::Error::other,
            );
            Err::<(), _>(failure.borrow_mut().take().unwrap())
        });
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn prior_typed_stop_prevents_a_later_failure_from_being_claimed() {
        let failure = RefCell::new(None);
        let outcome = with_typed_failure_scope(|earlier| {
            assert_eq!(earlier.capture(), Ok(true));
            let later = with_typed_failure_scope(|capture| {
                capture.retain_failure(
                    &failure,
                    || std::io::Error::from(std::io::ErrorKind::UnexpectedEof),
                    std::io::Error::other,
                );
                Ok::<_, std::io::Error>(())
            });
            assert!(later.is_ok());
            assert!(failure.borrow().is_none());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn prior_protocol_fault_precedes_a_later_typed_failure() {
        use super::super::super::{ProjectionError, root_scope};

        let _root = root_scope::RootScope::enter();
        root_scope::record_fault(ProjectionError::ZeroRoot);
        let failure = RefCell::new(None);
        let outcome = with_typed_failure_scope(|capture| {
            capture.retain_failure(
                &failure,
                || std::io::ErrorKind::UnexpectedEof,
                |protocol| {
                    assert_eq!(protocol, ProjectionError::ZeroRoot);
                    std::io::ErrorKind::InvalidData
                },
            );
            Err::<(), _>(std::io::Error::from(failure.borrow_mut().take().unwrap()))
        });
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::InvalidData)
        );
    }

    #[test]
    fn earlier_typed_stop_does_not_construct_the_later_failure() {
        let constructed = std::cell::Cell::new(false);
        let failure = RefCell::new(None);
        let outcome = with_typed_failure_scope(|earlier| {
            assert_eq!(earlier.capture(), Ok(true));
            let later = with_typed_failure_scope(|capture| {
                capture.retain_failure(
                    &failure,
                    || {
                        constructed.set(true);
                        std::io::Error::other("later failure")
                    },
                    std::io::Error::other,
                );
                Ok::<_, std::io::Error>(())
            });
            assert!(later.is_ok());
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert!(!constructed.get());
        assert!(failure.borrow().is_none());
    }
}
