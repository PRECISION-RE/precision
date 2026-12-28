//! The opening of a project over a store its holder lifted, run by the process that holds the store.

use std::error::Error;
use std::future::Future;
use std::sync::Arc;

use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::output;

/// The task that waits for a lift, opens the project over the lifted store, and hands the project on.
///
/// The opening runs on a blocking thread and cannot be aborted from outside, so the task is ended by
/// [`Self::finish`], which stops the wait for a lift and joins an opening already in flight: the project that opened
/// reaches its owner, who ends its session in order, instead of being dropped by an aborted task.
#[derive(Debug)]
pub(crate) struct Readmission {
    task: JoinHandle<()>,
    stop: Arc<Notify>,
}

impl Readmission {
    /// Waits for `lifted`; when it holds, runs `open` on a blocking thread and hands the opened value to `admit`.
    ///
    /// A failed opening is logged with the whole chain of its causes and handed to nobody.
    /// A stopped opening calls `stopped` without creating a failure or admitting a project.
    ///
    /// An opening that panics or is cancelled has no error of its own: `unfinished` receives what the runtime reported
    /// and returns the failure to keep and log, so every outcome but success ends in a recorded failure.
    pub(crate) fn spawn<T, E>(
        lifted: impl Future<Output = bool> + Send + 'static,
        open: impl FnOnce() -> Result<std::ops::ControlFlow<(), T>, E> + Send + 'static,
        admit: impl FnOnce(T) + Send + 'static,
        stopped: impl FnOnce() + Send + 'static,
        unfinished: impl FnOnce(String) -> E + Send + 'static,
    ) -> Self
    where
        T: Send + 'static,
        E: Error + Send + 'static,
    {
        let stop = Arc::new(Notify::new());
        let stop_notification = Arc::clone(&stop);
        let task = tokio::spawn(async move {
            tokio::select! {
                biased;
                () = stop_notification.notified() => return,
                lifted = lifted => {
                    if !lifted {
                        return;
                    }
                }
            }
            match tokio::task::spawn_blocking(open).await {
                Ok(Ok(std::ops::ControlFlow::Continue(opened))) => admit(opened),
                Ok(Ok(std::ops::ControlFlow::Break(()))) => stopped(),
                Ok(Err(error)) => output::failure(&format!(
                    "the store was lifted but the project cannot be opened
{}",
                    chain(&error)
                )),
                Err(error) => {
                    let failure = unfinished(unfinished_detail(error));
                    output::failure(&format!(
                        "the opening of the lifted project ended without an answer
{}",
                        chain(&failure)
                    ));
                }
            }
        });
        Self { task, stop }
    }

    /// Ends the wait for a lift and joins an opening in flight.
    pub(crate) async fn finish(self) {
        self.stop.notify_one();
        if let Err(error) = self.task.await {
            output::failure(&format!("the readmission task failed: {error}"));
        }
    }
}

/// What the runtime reported of a blocking task that ended without a result: the message of its panic when it
/// panicked.
fn unfinished_detail(error: tokio::task::JoinError) -> String {
    match error.try_into_panic() {
        Ok(payload) => payload
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .map_or_else(
                || "the opening panicked".to_owned(),
                |text| format!("the opening panicked: {text}"),
            ),
        Err(error) => error.to_string(),
    }
}

/// The error and each of its causes, one per line, the causes indented.
fn chain(error: &(dyn Error + 'static)) -> String {
    let mut lines = vec![format!("error: {error}")];
    lines.extend(
        std::iter::successors(error.source(), |cause| (*cause).source())
            .map(|cause| format!("  caused by: {cause}")),
    );
    lines.join(
        "
",
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::Readmission;

    /// The failure a test keeps for an opening that ended without an answer.
    #[derive(Debug, thiserror::Error)]
    #[error("unfinished: {0}")]
    struct Unfinished(String);

    #[tokio::test]
    async fn an_opening_in_flight_is_joined_and_its_project_reaches_its_owner() {
        let started = Arc::new(AtomicUsize::new(0));
        let admitted = Arc::new(AtomicUsize::new(0));
        let (begun, ended) = (Arc::clone(&started), Arc::clone(&admitted));
        let readmission = Readmission::spawn(
            std::future::ready(true),
            move || {
                begun.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(300));
                Ok::<_, Unfinished>(std::ops::ControlFlow::Continue(7_usize))
            },
            move |opened| {
                ended.fetch_add(opened, Ordering::SeqCst);
            },
            || panic!("completed opening must not stop"),
            Unfinished,
        );
        while started.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        readmission.finish().await;

        assert_eq!(
            admitted.load(Ordering::SeqCst),
            7,
            "the opening that was in flight was joined, not dropped"
        );
    }

    #[tokio::test]
    async fn the_wait_for_a_lift_that_never_comes_ends_without_opening() {
        let opened = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&opened);
        let readmission = Readmission::spawn(
            std::future::pending::<bool>(),
            move || {
                counted.fetch_add(1, Ordering::SeqCst);
                Ok::<_, Unfinished>(std::ops::ControlFlow::Continue(()))
            },
            |()| {},
            || panic!("opening was not started"),
            Unfinished,
        );

        readmission.finish().await;

        assert_eq!(opened.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_stopped_opening_is_not_admitted_or_reported_as_failure() {
        let (sent, received) = tokio::sync::oneshot::channel();
        let readmission = Readmission::spawn(
            std::future::ready(true),
            || Ok::<_, Unfinished>(std::ops::ControlFlow::<(), ()>::Break(())),
            |()| panic!("stopped opening must not be admitted"),
            move || {
                sent.send(()).unwrap();
            },
            |_| panic!("neutral stop has no failure"),
        );
        received.await.unwrap();
        readmission.finish().await;
    }

    #[tokio::test]
    async fn an_opening_that_panics_ends_in_a_recorded_failure() {
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let started = Arc::new(AtomicUsize::new(0));
        let begun = Arc::clone(&started);
        let kept = Arc::clone(&recorded);
        let readmission = Readmission::spawn(
            std::future::ready(true),
            move || -> Result<std::ops::ControlFlow<()>, Unfinished> {
                begun.fetch_add(1, Ordering::SeqCst);
                panic!("the journal lost its footing")
            },
            |()| {},
            || panic!("panic is not a neutral stop"),
            move |detail| {
                kept.lock().unwrap().push(detail.clone());
                Unfinished(detail)
            },
        );
        while started.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        readmission.finish().await;

        let recorded = recorded.lock().unwrap();
        assert_eq!(recorded.len(), 1, "the panic was recorded exactly once");
        assert!(
            recorded[0].contains("the journal lost its footing"),
            "the record carries what the panic said: {recorded:?}"
        );
    }
}
