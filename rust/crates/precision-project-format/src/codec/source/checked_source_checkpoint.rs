use std::cell::RefCell;
use std::error::Error;
use std::ops::ControlFlow;

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::TypedFailureCapture;

use crate::codec::SourceError;

pub(super) struct CheckedSourceCheckpoint<
    'scope,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
> {
    callback: SourceCheckpoint<'scope, C>,
    _residency: MemoryReservation<'workspace, 'resources, A>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceCheckpointStatus {
    Continue,
    Stopped,
    Selected,
}

/// The checked callback and its first failure, kept by the owning source scope.
pub(super) struct SourceCheckpoint<'scope, C: Error + 'static> {
    callback: &'scope dyn Fn() -> Result<(), C>,
    capture: &'scope TypedFailureCapture,
    failure: RefCell<Option<C>>,
}

impl<'scope, 'workspace, 'resources, A: ResourceAdmission + ?Sized, C: Error + 'static>
    CheckedSourceCheckpoint<'scope, 'workspace, 'resources, A, C>
{
    pub(super) fn new(
        callback: &'scope dyn Fn() -> Result<(), C>,
        capture: &'scope TypedFailureCapture,
        memory: &'workspace ScopedMemory<'resources, A>,
        offset: usize,
    ) -> Result<ControlFlow<(), Self>, SourceError<A::Error, std::convert::Infallible, C>> {
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let bytes = memory.checked_bytes(
            size_of::<Self>() as u64,
            SourceCheckpoint::<C>::callback_bytes() as u64,
        );
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let bytes = bytes.map_err(|source| SourceError::Admission { offset, source })?;
        let residency = memory.reserve(bytes);
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let residency = residency.map_err(|source| SourceError::Admission { offset, source })?;
        Ok(ControlFlow::Continue(Self {
            callback: SourceCheckpoint::new(callback, capture),
            _residency: residency,
        }))
    }

    pub(super) fn check(&self) -> ControlFlow<()> {
        self.callback.check()
    }

    pub(super) fn take_failure(&self) -> Option<C> {
        self.callback.take_failure()
    }

    pub(super) const fn admitted_checkpoint(&self) -> &SourceCheckpoint<'scope, C> {
        &self.callback
    }
}

impl<'scope, C: Error + 'static> SourceCheckpoint<'scope, C> {
    pub(super) const fn callback_bytes() -> usize {
        size_of::<Result<(), C>>() + size_of::<SourceCheckpointStatus>()
    }

    pub(super) fn new(
        callback: &'scope dyn Fn() -> Result<(), C>,
        capture: &'scope TypedFailureCapture,
    ) -> Self {
        Self {
            callback,
            capture,
            failure: RefCell::new(None),
        }
    }

    pub(super) fn check(&self) -> ControlFlow<()> {
        match self.check_status() {
            SourceCheckpointStatus::Continue => ControlFlow::Continue(()),
            SourceCheckpointStatus::Stopped | SourceCheckpointStatus::Selected => {
                ControlFlow::Break(())
            }
        }
    }

    /// Identifies the invocation that actually selected the first original cause.
    pub(super) fn check_status(&self) -> SourceCheckpointStatus {
        if self.failure.borrow().is_some() {
            return SourceCheckpointStatus::Stopped;
        }
        if !matches!(
            precision_wire_model::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        ) {
            return SourceCheckpointStatus::Stopped;
        }
        match (self.callback)() {
            Ok(()) => match precision_wire_model::projection_checkpoint() {
                Ok(ControlFlow::Continue(())) => SourceCheckpointStatus::Continue,
                Ok(ControlFlow::Break(())) | Err(_) => SourceCheckpointStatus::Stopped,
            },
            Err(source) => {
                if self.failure.borrow().is_none() && matches!(self.capture.capture(), Ok(true)) {
                    *self.failure.borrow_mut() = Some(source);
                    return SourceCheckpointStatus::Selected;
                }
                SourceCheckpointStatus::Stopped
            }
        }
    }

    pub(super) fn take_failure(&self) -> Option<C> {
        self.failure.borrow_mut().take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::ResourceBounds;
    use std::cell::Cell;

    #[test]
    fn reentrant_checkpoint_keeps_the_first_selected_cause() {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let reenter = Cell::new(None::<&dyn Fn() -> SourceCheckpointStatus>);
            let nested = Cell::new(false);
            let callback = || {
                if nested.replace(true) {
                    return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
                }
                let check = reenter.get().unwrap();
                assert_eq!(check(), SourceCheckpointStatus::Selected);
                Err(std::io::Error::from(std::io::ErrorKind::Interrupted))
            };
            let checkpoint = SourceCheckpoint::new(&callback, capture);
            let check = || checkpoint.check_status();
            reenter.set(Some(&check));
            assert_eq!(checkpoint.check_status(), SourceCheckpointStatus::Stopped);
            reenter.set(None);
            Err::<(), _>(checkpoint.take_failure().unwrap())
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::TimedOut)
        );
    }

    #[test]
    fn first_checkpoint_failure_stops_replay_and_releases_the_shared_reservation() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let calls = Cell::new(0);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let callback = || {
                calls.set(calls.get() + 1);
                Err(std::io::Error::from(std::io::ErrorKind::TimedOut))
            };
            let ControlFlow::Continue(checkpoint) =
                CheckedSourceCheckpoint::new(&callback, capture, &memory, 7).unwrap()
            else {
                panic!("unexpected prior stop");
            };
            assert!(checkpoint.check().is_break());
            assert!(checkpoint.check().is_break());
            assert_eq!(calls.get(), 1);
            assert!(memory.retained_bytes() > 32);
            Err::<(), _>(checkpoint.take_failure().unwrap())
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::TimedOut)
        );
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn an_existing_typed_stop_prevents_the_checkpoint_callback() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let calls = Cell::new(0);
        let outcome = precision_wire_model::with_typed_failure_scope(|earlier| {
            assert_eq!(earlier.capture(), Ok(true));
            precision_wire_model::with_typed_failure_scope(|capture| {
                let callback = || {
                    calls.set(calls.get() + 1);
                    Ok::<(), std::io::Error>(())
                };
                assert!(matches!(
                    CheckedSourceCheckpoint::new(&callback, capture, &memory, 0),
                    Ok(ControlFlow::Break(()))
                ));
                assert_eq!(memory.retained_bytes(), 0);
                Ok::<_, std::io::Error>(())
            })
            .unwrap();
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn a_typed_stop_created_by_the_callback_prevents_later_source_work() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let outcome = precision_wire_model::with_typed_failure_scope(|earlier| {
            precision_wire_model::with_typed_failure_scope(|capture| {
                let callback = || {
                    assert_eq!(earlier.capture(), Ok(true));
                    Ok::<(), std::io::Error>(())
                };
                let ControlFlow::Continue(checkpoint) =
                    CheckedSourceCheckpoint::new(&callback, capture, &memory, 0).unwrap()
                else {
                    panic!("unexpected prior stop");
                };
                assert!(checkpoint.check().is_break());
                assert!(checkpoint.take_failure().is_none());
                Ok::<_, std::io::Error>(())
            })
            .unwrap();
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checkpoint_frame_admission_keeps_a_live_sibling_and_releases_exactly() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};
        type Frame<'a> = CheckedSourceCheckpoint<'a, 'a, 'a, ResourceBounds, std::io::Error>;
        let frame = (size_of::<Frame<'_>>()
            + size_of::<Result<(), std::io::Error>>()
            + size_of::<ControlFlow<()>>()) as u64;
        for admitted in [frame - 1, frame] {
            let limit = 32 + admitted;
            let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(32).unwrap();
            precision_wire_model::with_typed_failure_scope(|capture| {
                let callback = || Ok::<(), std::io::Error>(());
                let result = CheckedSourceCheckpoint::new(&callback, capture, &memory, 7);
                if admitted == frame {
                    let ControlFlow::Continue(checkpoint) = result.unwrap() else { panic!("unexpected prior stop"); };
                    assert_eq!(memory.retained_bytes(), 32 + frame);
                    assert!(checkpoint.check().is_continue());
                    drop(checkpoint);
                } else {
                    assert!(matches!(result, Err(SourceError::Admission { offset: 7, source: ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted } }) if actual == limit && attempted == 32 + frame));
                }
                Ok::<_, std::io::Error>(())
            }).unwrap();
            assert_eq!(memory.retained_bytes(), 32);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}
