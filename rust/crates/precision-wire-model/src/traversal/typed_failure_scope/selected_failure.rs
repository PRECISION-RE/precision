use std::{cell::RefCell, convert::Infallible};

use crate::ModelProjectionError;

use super::TypedFailureCapture;

/// A selected concrete failure or an earlier located source failure.
#[derive(Debug)]
pub enum SelectedFailure<E> {
    /// The concrete failure selected by the capture.
    Failure(E),
    /// The earlier source failure, including its occurrence.
    Source(ModelProjectionError<Infallible>),
}

/// Selects one failure before running its deferred constructor.
///
/// A pending typed stop rejects the constructor without invoking it.
/// The capture and destination must remain live through their caller's cleanup.
/// The caller owns admission for the destination and deferred constructor.
pub fn select_failure<E>(
    capture: &TypedFailureCapture,
    selected: &RefCell<Option<SelectedFailure<E>>>,
    construct: impl FnOnce() -> E,
) {
    let already_selected = { selected.borrow().is_some() };
    if already_selected {
        return;
    }
    match capture.capture_located() {
        Ok(true) => {
            let failure = construct();
            *selected.borrow_mut() = Some(SelectedFailure::Failure(failure));
        }
        Ok(false) => {}
        Err(source) => {
            *selected.borrow_mut() = Some(SelectedFailure::Source(source.into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        io,
    };

    use super::{SelectedFailure, select_failure};
    use crate::{TypedFailureBoundaryError, with_typed_failure_scope};

    #[test]
    fn deferred_mapping_cannot_replace_its_claim_during_reentry() {
        let selected = RefCell::new(None);
        let nested_called = Cell::new(false);
        let outcome = with_typed_failure_scope(|capture| {
            select_failure(capture, &selected, || {
                select_failure(capture, &selected, || {
                    nested_called.set(true);
                    io::Error::from(io::ErrorKind::AlreadyExists)
                });
                io::Error::from(io::ErrorKind::InvalidData)
            });
            let Some(SelectedFailure::Failure(source)) = selected.borrow_mut().take() else {
                panic!("original failure was not selected");
            };
            Err::<(), _>(source)
        });
        assert!(!nested_called.get());
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source))
            if source.kind() == io::ErrorKind::InvalidData)
        );
    }

    #[test]
    fn prior_typed_stop_skips_the_deferred_constructor() {
        let selected = RefCell::<Option<SelectedFailure<io::Error>>>::new(None);
        let called = Cell::new(false);
        let outcome = with_typed_failure_scope(|earlier| {
            assert_eq!(earlier.capture(), Ok(true));
            let later = with_typed_failure_scope(|capture| {
                select_failure(capture, &selected, || {
                    called.set(true);
                    io::Error::from(io::ErrorKind::InvalidData)
                });
                Ok::<_, io::Error>(())
            });
            assert!(later.is_ok());
            Err::<(), _>(io::Error::from(io::ErrorKind::Interrupted))
        });
        assert!(!called.get());
        assert!(selected.into_inner().is_none());
        assert!(
            matches!(outcome, Err(TypedFailureBoundaryError::Operation(source))
            if source.kind() == io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn earlier_source_failure_is_installed_before_rejected_state_drops() {
        struct Rejected<'a> {
            selected: &'a RefCell<Option<SelectedFailure<io::Error>>>,
            observed: &'a Cell<bool>,
        }
        impl Drop for Rejected<'_> {
            fn drop(&mut self) {
                self.observed.set(matches!(
                    self.selected.borrow().as_ref(),
                    Some(SelectedFailure::Source(
                        crate::ModelProjectionError::Occurrence {
                            index: 3,
                            source: crate::ProjectionError::ZeroRoot,
                        }
                    ))
                ));
            }
        }

        let _scope = crate::traversal::root_scope::RootScope::enter();
        let selected = RefCell::new(None);
        let observed = Cell::new(false);
        let capture = super::TypedFailureCapture::new();
        crate::traversal::root_scope::with_occurrence(3, || {
            crate::traversal::root_scope::record_located(crate::ProjectionError::ZeroRoot)
        });
        let rejected = Rejected {
            selected: &selected,
            observed: &observed,
        };
        select_failure(&capture, &selected, move || {
            drop(rejected);
            io::Error::from(io::ErrorKind::InvalidData)
        });
        assert!(observed.get());
        assert!(matches!(
            selected.into_inner(),
            Some(SelectedFailure::Source(_))
        ));
    }
}
