use std::thread;

use connectrpc::ConnectError;
use futures_channel::oneshot;

use crate::errors::ErrorCodes;
use crate::tasks::FollowedRequest;

/// Runs `work` on a thread of its own and waits for it without blocking the thread that polls.
///
/// Synchronous work runs outside the connection's polling thread.
/// Work for a followed request runs under its cancellation.
/// A thread that cannot run `work` to the end yields a generic internal response, its diagnostic logged.
///
/// # Errors
///
/// The error `work` returns, or an `internal` error when the thread cannot run it to the end.
pub(crate) async fn blocking_call<T, F>(work: F) -> Result<T, ConnectError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, ConnectError> + Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    let followed = FollowedRequest::current();
    thread::Builder::new()
        .name("precision-operation".to_owned())
        .spawn(move || {
            // A receiver that is gone means the caller gave up; there is nobody to tell.
            let result = match followed {
                // The request is over only once this work ended, also when its caller left.
                Some(request) => {
                    let result = request.enter(work);
                    request.answered(&result);
                    result
                }
                None => work(),
            };
            sender.send(result).ok();
        })
        .map_err(ErrorCodes::internal)?;
    receiver.await.map_err(ErrorCodes::internal)?
}

#[cfg(test)]
mod tests {
    use super::blocking_call;
    use std::ops::ControlFlow;

    #[test]
    fn a_fresh_worker_does_not_inherit_the_callers_typed_stop() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let outcome = runtime
                .block_on(blocking_call(|| {
                    Ok::<_, connectrpc::ConnectError>(precision_wire_model::projection_checkpoint())
                }))
                .unwrap()
                .unwrap();
            assert_eq!(outcome, ControlFlow::Continue(()));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
