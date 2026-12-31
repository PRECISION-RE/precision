use connectrpc::ConnectError;
use connectrpc::client::{BoxFuture, ClientBody, ClientTransport};
use http::{HeaderValue, Request, Response};
use precision_attribution::AttributionRecord;
use precision_contract::precision::operation::v1::TASK_SERVICE_CANCEL_TASK_SPEC;
use precision_resource_bounds::ResourceBounds;
use precision_transport::{LocalBody, LocalTransport};

use super::{CallFailure, RawCall};
use crate::constants::TASK_HEADER;

/// A transport whose requests are made under a task, so that the daemon follows them and can cancel them.
#[derive(Debug, Clone)]
pub struct TaskTransport {
    transport: LocalTransport,
    task: Option<HeaderValue>,
}

impl TaskTransport {
    /// The requests over `transport` made under the task `task_id`, or under none.
    ///
    /// An identifier a header cannot carry is left out, and the requests are then not followed.
    #[must_use]
    pub fn new(transport: LocalTransport, task_id: Option<&str>) -> Self {
        Self {
            transport,
            task: task_id.and_then(|id| HeaderValue::from_str(id).ok()),
        }
    }
}

impl ClientTransport for TaskTransport {
    type ResponseBody = LocalBody;
    type Error = ConnectError;

    fn send(
        &self,
        mut request: Request<ClientBody>,
    ) -> BoxFuture<'static, Result<Response<Self::ResponseBody>, Self::Error>> {
        if let Some(task) = &self.task {
            request.headers_mut().insert(TASK_HEADER, task.clone());
        }
        self.transport.send(request)
    }
}

impl RawCall {
    /// Asks the daemon to cancel the requests it follows under the task `task_id`.
    ///
    /// # Errors
    ///
    /// The errors of [`Self::send_bounded`]; `not_found` while the daemon follows no request under `task_id`.
    pub async fn cancel_task(
        transport: &LocalTransport,
        who: &AttributionRecord,
        task_id: &str,
        bounds: &ResourceBounds,
    ) -> Result<String, CallFailure> {
        let body = serde_json::json!({ "taskId": task_id }).to_string();
        let path = TASK_SERVICE_CANCEL_TASK_SPEC.procedure;
        Self::send_bounded(transport, who, path, &body, bounds).await
    }
}
