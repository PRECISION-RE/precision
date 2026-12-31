use std::cell::RefCell;
use std::sync::Arc;

use connectrpc::ConnectError;
use precision_pass_host::Cancellation;

use super::task_runtime::TaskRuntime;

thread_local! {
    /// The followed request this thread works for.
    static CURRENT: RefCell<Option<FollowedRequest>> = const { RefCell::new(None) };
}

#[derive(Debug)]
struct Followed {
    runtime: TaskRuntime,
    id: String,
    cancellation: Cancellation,
}

impl Drop for Followed {
    fn drop(&mut self) {
        self.runtime.released(&self.id);
    }
}

/// One request a caller follows as a task, held by its answer and by the thread that works for it.
///
/// The request is over when the last holder drops it.
#[derive(Debug, Clone)]
pub(crate) struct FollowedRequest {
    followed: Arc<Followed>,
}

impl FollowedRequest {
    pub(super) fn new(runtime: TaskRuntime, id: String, cancellation: Cancellation) -> Self {
        Self {
            followed: Arc::new(Followed {
                runtime,
                id,
                cancellation,
            }),
        }
    }

    /// The followed request the current thread works for.
    pub(crate) fn current() -> Option<Self> {
        CURRENT.with_borrow(Clone::clone)
    }

    pub(crate) fn cancellation(&self) -> &Cancellation {
        &self.followed.cancellation
    }

    /// Runs `work` for this request on the current thread, under its cancellation.
    pub(crate) fn enter<T>(&self, work: impl FnOnce() -> T) -> T {
        /// Puts back what the thread worked for, also when the work panics.
        struct Restore(Option<FollowedRequest>);

        impl Drop for Restore {
            fn drop(&mut self) {
                CURRENT.replace(self.0.take());
            }
        }

        let _restore = Restore(CURRENT.replace(Some(self.clone())));
        self.followed.cancellation.enter(work)
    }

    /// Records the answer of the request.
    pub(crate) fn answered<T>(&self, answer: &Result<T, ConnectError>) {
        let failure = answer.as_ref().err().map(|error| {
            error
                .message
                .clone()
                .unwrap_or_else(|| format!("{:?}", error.code))
        });
        self.followed.runtime.answered(&self.followed.id, failure);
    }
}
