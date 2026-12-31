use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use connectrpc::ConnectError;
use connectrpc::dispatcher::UnaryResult;

use super::followed_request::FollowedRequest;
use crate::constants::CANCELLED_CALL_MESSAGE;

/// The answer of a followed request, worked for under its cancellation.
///
/// A call that stopped for its cancellation changed nothing: it answers that stop, whatever its work returned.
/// A caller that leaves before the answer asks for the cancellation.
pub(crate) struct FollowedAnswer {
    answer: UnaryResult,
    request: FollowedRequest,
    given: bool,
}

impl FollowedAnswer {
    pub(crate) fn new(answer: UnaryResult, request: FollowedRequest) -> Self {
        Self {
            answer,
            request,
            given: false,
        }
    }
}

impl Future for FollowedAnswer {
    type Output = <UnaryResult as Future>::Output;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let request = self.request.clone();
        let Poll::Ready(answer) = request.enter(|| self.answer.as_mut().poll(context)) else {
            return Poll::Pending;
        };
        self.given = true;
        let answer = if request.cancellation().stopped() {
            Err(ConnectError::canceled(CANCELLED_CALL_MESSAGE))
        } else {
            answer
        };
        request.answered(&answer);
        Poll::Ready(answer)
    }
}

impl Drop for FollowedAnswer {
    fn drop(&mut self) {
        if !self.given {
            self.request.cancellation().request();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use super::FollowedAnswer;
    use crate::tasks::{TaskRuntime, TaskStatus};

    const ID: &str = "task-000102030405060708090a0b0c0d0e0f";

    #[test]
    fn a_caller_that_leaves_before_its_answer_asks_for_the_cancellation() {
        let runtime = TaskRuntime::new();
        let request = runtime.follow(ID, "LoadInput is running").unwrap();
        let cancellation = request.cancellation().clone();
        let answer = FollowedAnswer::new(Box::pin(pending()), request);
        assert!(!cancellation.requested());

        drop(answer);

        assert!(cancellation.requested());
        // Nothing observed the request: the work was not stopped, and the task does not say it was.
        assert_eq!(runtime.get(ID).unwrap().status(), TaskStatus::Completed);
    }
}
