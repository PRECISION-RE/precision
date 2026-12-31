//! The cancellation of one call, observed where the work already looks at its deadline.

use std::cell::RefCell;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::error::CallCancelled;

thread_local! {
    /// The cancellation of the call this thread works for.
    static CURRENT: RefCell<Option<Cancellation>> = const { RefCell::new(None) };
}

/// How far a call went in answer to its cancellation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Progress {
    /// Nothing is changed yet and no cancellation was observed.
    #[default]
    Open,
    /// The work observed the cancellation: it changes nothing from here.
    Stopped,
    /// The work started its change: it runs to its end.
    Committed,
}

#[derive(Debug, Default)]
struct State {
    requested: bool,
    progress: Progress,
}

/// The cancellation of one call: asked for at any moment, honoured only before the call changes anything.
///
/// The work observes it at every checkpoint of its passes, and at [`commit_call_change`] before its first change.
/// A call that stopped changed nothing, and a call that started its change is never stopped.
/// Clones share one cancellation.
#[derive(Debug, Clone, Default)]
pub struct Cancellation {
    state: Arc<Mutex<State>>,
}

impl Cancellation {
    /// A call nobody asked to cancel.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks for the cancellation of the call.
    pub fn request(&self) {
        self.state().requested = true;
    }

    /// Whether the cancellation was asked for.
    #[must_use]
    pub fn requested(&self) -> bool {
        self.state().requested
    }

    /// Whether the work stopped for the cancellation, having changed nothing.
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.state().progress == Progress::Stopped
    }

    /// Runs `work` as the work of this call on the current thread.
    pub fn enter<T>(&self, work: impl FnOnce() -> T) -> T {
        /// Puts back the call the thread worked for, also when the work panics.
        struct Restore(Option<Cancellation>);

        impl Drop for Restore {
            fn drop(&mut self) {
                CURRENT.replace(self.0.take());
            }
        }

        let _restore = Restore(CURRENT.replace(Some(self.clone())));
        work()
    }

    /// The cancellation of the call the current thread works for.
    #[must_use]
    pub fn current() -> Option<Self> {
        CURRENT.with_borrow(Clone::clone)
    }

    /// The checkpoint of the current call.
    ///
    /// # Errors
    ///
    /// [`CallCancelled`] once the cancellation was asked for, unless the change already started.
    pub(super) fn checkpoint() -> Result<(), CallCancelled> {
        CURRENT.with_borrow(|current| current.as_ref().map_or(Ok(()), Self::observe))
    }

    fn observe(&self) -> Result<(), CallCancelled> {
        Self::stop_when_asked(&mut self.state())
    }

    /// Stops a call that was asked to cancel before its change, under the lock the caller holds.
    fn stop_when_asked(state: &mut State) -> Result<(), CallCancelled> {
        match state.progress {
            Progress::Open if state.requested => {
                state.progress = Progress::Stopped;
                Err(CallCancelled)
            }
            Progress::Stopped => Err(CallCancelled),
            Progress::Open | Progress::Committed => Ok(()),
        }
    }

    fn commit(&self) -> ControlFlow<()> {
        // One lock: no other request of the call stops between the look and the change of the state.
        let mut state = self.state();
        if Self::stop_when_asked(&mut state).is_err() {
            return ControlFlow::Break(());
        }
        state.progress = Progress::Committed;
        ControlFlow::Continue(())
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Passes the point before the first change of the current call.
///
/// `Break` when the call was cancelled: the caller changes nothing and stops.
/// `Continue` otherwise, and from then on the call runs to its end.
/// A thread that works for no call continues.
pub fn commit_call_change() -> ControlFlow<()> {
    Cancellation::current().map_or(ControlFlow::Continue(()), |call| call.commit())
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::{Cancellation, commit_call_change};
    use crate::execution::error::CallCancelled;

    #[test]
    fn a_thread_that_works_for_no_call_is_never_stopped() {
        assert_eq!(Cancellation::checkpoint(), Ok(()));
        assert_eq!(commit_call_change(), ControlFlow::Continue(()));
    }

    #[test]
    fn a_request_stops_the_next_checkpoint_and_the_change() {
        let call = Cancellation::new();
        call.enter(|| {
            assert_eq!(Cancellation::checkpoint(), Ok(()));
            call.request();
            assert!(!call.stopped(), "nothing observed it yet");
            assert_eq!(Cancellation::checkpoint(), Err(CallCancelled));
            assert_eq!(Cancellation::checkpoint(), Err(CallCancelled));
            assert_eq!(commit_call_change(), ControlFlow::Break(()));
        });
        assert!(call.stopped());
        assert!(call.requested());
    }

    #[test]
    fn a_request_before_the_change_stops_it_without_a_checkpoint() {
        let call = Cancellation::new();
        call.request();

        let change = call.enter(commit_call_change);

        assert_eq!(change, ControlFlow::Break(()));
        assert!(call.stopped());
    }

    #[test]
    fn a_request_after_the_change_started_stops_nothing() {
        let call = Cancellation::new();
        call.enter(|| {
            assert_eq!(commit_call_change(), ControlFlow::Continue(()));
            call.request();
            assert_eq!(Cancellation::checkpoint(), Ok(()));
            assert_eq!(commit_call_change(), ControlFlow::Continue(()));
        });
        assert!(!call.stopped());
        assert!(call.requested());
    }

    #[test]
    fn a_stop_told_to_one_request_is_never_overwritten_by_the_change_of_another() {
        const ROUNDS: usize = 200_000;
        let calls: Vec<Cancellation> = (0..ROUNDS).map(|_| Cancellation::new()).collect();
        // Both threads spin to each round, so that their steps on one call overlap.
        let arrived = AtomicUsize::new(0);
        let meet = |round: usize| {
            arrived.fetch_add(1, Ordering::SeqCst);
            while arrived.load(Ordering::SeqCst) < 2 * (round + 1) {
                std::hint::spin_loop();
            }
        };

        let (stopped, committed) = thread::scope(|scope| {
            let stopping = scope.spawn(|| {
                calls
                    .iter()
                    .enumerate()
                    .map(|(round, call)| {
                        meet(round);
                        call.enter(|| {
                            call.request();
                            Cancellation::checkpoint().is_err()
                        })
                    })
                    .collect::<Vec<_>>()
            });
            let committed: Vec<bool> = calls
                .iter()
                .enumerate()
                .map(|(round, call)| {
                    meet(round);
                    call.enter(commit_call_change).is_continue()
                })
                .collect();
            (stopping.join().unwrap(), committed)
        });

        let both = stopped
            .iter()
            .zip(&committed)
            .filter(|(stopped, committed)| **stopped && **committed)
            .count();
        assert_eq!(
            both, 0,
            "rounds in which one request stopped and another changed"
        );
    }

    #[test]
    fn the_call_of_a_thread_is_its_own_and_is_put_back() {
        let outer = Cancellation::new();
        let inner = Cancellation::new();
        inner.request();
        outer.enter(|| {
            inner.enter(|| assert_eq!(Cancellation::checkpoint(), Err(CallCancelled)));
            assert_eq!(Cancellation::checkpoint(), Ok(()));
            thread::scope(|scope| {
                scope.spawn(|| assert!(Cancellation::current().is_none()));
            });
        });
        assert!(Cancellation::current().is_none());
    }
}
