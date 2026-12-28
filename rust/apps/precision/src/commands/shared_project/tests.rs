//! Exercise route lifetimes at their handoff points without waiting for wall-clock intervals.

use super::SharedProject;
use crate::error::ApplicationError;
use precision_transport::TransportError;
use tokio::sync::oneshot;
use tokio::sync::oneshot::error::TryRecvError;

#[tokio::test]
async fn a_listener_failure_keeps_checkpoints_available_to_the_open_stdio_session() {
    let (failed, gone) = oneshot::channel();
    let (edited, pending) = oneshot::channel();
    let (recorded, committed) = oneshot::channel();
    let stdio = async {
        gone.await.unwrap();
        edited.send(()).unwrap();
        committed.await.unwrap();
        Ok(())
    };
    let result = SharedProject::share(
        stdio,
        async move |_closing| {
            failed.send(()).unwrap();
            Err(TransportError::Accept {
                source: std::io::Error::other("listener lost after binding"),
            }
            .into())
        },
        async move |mut ending| {
            pending.await.unwrap();
            assert_eq!(ending.try_recv(), Err(TryRecvError::Empty));
            recorded.send(()).unwrap();
            assert!(ending.await.is_err());
        },
    )
    .await;
    assert!(matches!(
        result,
        Err(ApplicationError::Daemon(TransportError::Accept { .. }))
    ));
}

#[tokio::test]
async fn closing_stdio_drains_clients_before_the_checkpoint_worker_is_joined() {
    let (draining, drain) = oneshot::channel();
    let (release, released) = oneshot::channel();
    let (joined, finished) = oneshot::channel::<()>();
    SharedProject::share(
        std::future::ready(Ok(())),
        async move |closing| {
            assert!(closing.await.is_err());
            draining.send(()).unwrap();
            released.await.unwrap();
            Ok(())
        },
        async move |mut ending| {
            drain.await.unwrap();
            assert_eq!(ending.try_recv(), Err(TryRecvError::Empty));
            release.send(()).unwrap();
            assert!(ending.await.is_err());
            tokio::task::yield_now().await;
            joined.send(()).unwrap();
        },
    )
    .await
    .unwrap();
    finished.await.unwrap();
}
