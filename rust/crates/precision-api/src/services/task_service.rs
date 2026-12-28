use std::future::{Future, ready};
use std::sync::Arc;

use connectrpc::{ConnectError, ErrorCode, RequestContext, ServiceRequest, ServiceResult};
use precision_contract::precision::operation::v1::{
    CancelTaskRequest, CancelTaskResponse, GetTaskRequest, GetTaskResponse, ListTasksRequest,
    ListTasksResponse, TaskService,
};
use precision_store::Store;
use precision_version_control::VersionControl;

use super::api_state::ApiState;
use crate::errors::{ErrorCodes, RequestValidation};
use crate::mapping::{PageSize, TaskMapping};
use crate::tasks::TaskSnapshot;

/// The handlers of the operations on the tasks of the long operations.
///
/// The tasks live in memory, so the handlers answer at once and never wait.
#[derive(Debug)]
pub struct TaskHandlers<S: Store, V: VersionControl> {
    state: Arc<ApiState<S, V>>,
}

impl<S, V> TaskHandlers<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    /// The handlers over the shared state of the API.
    #[must_use]
    pub const fn new(state: Arc<ApiState<S, V>>) -> Self {
        Self { state }
    }

    /// The task as the wire carries it; a time that cannot be written is the daemon's own failure.
    fn wire(
        task: &TaskSnapshot,
    ) -> Result<precision_contract::precision::operation::v1::Task, ConnectError> {
        TaskMapping::task(task).map_err(ErrorCodes::internal)
    }

    fn get(&self, message: &GetTaskRequest) -> Result<GetTaskResponse, ConnectError> {
        RequestValidation::check(message)?;
        let task = self.state.tasks().get(&message.task_id).ok_or_else(|| {
            ConnectError::new(
                ErrorCode::NotFound,
                format!("the daemon knows no task {:?}", message.task_id),
            )
        })?;
        Ok(GetTaskResponse {
            task: Self::wire(&task)?.into(),
            ..GetTaskResponse::default()
        })
    }

    fn cancel(&self, message: &CancelTaskRequest) -> Result<CancelTaskResponse, ConnectError> {
        RequestValidation::check(message)?;
        let task = self.state.tasks().cancel(&message.task_id)?;
        Ok(CancelTaskResponse {
            task: Self::wire(&task)?.into(),
            ..CancelTaskResponse::default()
        })
    }

    fn list(&self, message: &ListTasksRequest) -> Result<ListTasksResponse, ConnectError> {
        RequestValidation::check(message)?;
        let limit = PageSize::coerce(0, self.state.operations().bounds())?;
        let (tasks, next) = self.state.tasks().list(message.cursor.as_deref(), limit)?;
        Ok(ListTasksResponse {
            tasks: tasks.iter().map(Self::wire).collect::<Result<_, _>>()?,
            next_cursor: next,
            ..ListTasksResponse::default()
        })
    }
}

#[allow(
    refining_impl_trait,
    reason = "the guide form of a handler returns its own future type, which refines the generated trait's"
)]
impl<S, V> TaskService for TaskHandlers<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    fn get_task(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, GetTaskRequest>,
    ) -> impl Future<Output = ServiceResult<GetTaskResponse>> + Send {
        ready(self.get(&request.to_owned_message()).map(Into::into))
    }

    fn cancel_task(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, CancelTaskRequest>,
    ) -> impl Future<Output = ServiceResult<CancelTaskResponse>> + Send {
        ready(self.cancel(&request.to_owned_message()).map(Into::into))
    }

    fn list_tasks(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, ListTasksRequest>,
    ) -> impl Future<Output = ServiceResult<ListTasksResponse>> + Send {
        ready(self.list(&request.to_owned_message()).map(Into::into))
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::time::{Duration, UNIX_EPOCH};

    use connectrpc::ErrorCode;
    use precision_store_redb::RedbStore;
    use precision_version_control_gix::GixVersionControl;

    use super::TaskHandlers;
    use crate::errors::test_error_log::TestErrorLog;
    use crate::tasks::{TaskSnapshot, TaskStatus, TaskTimeError};

    #[test]
    fn a_task_time_failure_is_private_and_keeps_its_server_cause() {
        let before_epoch = UNIX_EPOCH - Duration::from_secs(1);
        let task = TaskSnapshot::builder()
            .id("task".into())
            .status(TaskStatus::Working)
            .message("working".into())
            .created_at(before_epoch)
            .updated_at(before_epoch)
            .build();
        let log = TestErrorLog::default();

        let connect =
            log.capture(|| TaskHandlers::<RedbStore, GixVersionControl>::wire(&task).unwrap_err());

        assert_eq!(connect.code, ErrorCode::Internal);
        assert_eq!(connect.message.as_deref(), Some("internal server error"));
        let source = connect
            .source()
            .unwrap()
            .downcast_ref::<TaskTimeError>()
            .unwrap();
        assert!(matches!(source, TaskTimeError::BeforeEpoch(_)));
        assert!(source.source().is_some());
        assert!(log.text().contains(&source.to_string()));
        assert!(log.text().contains("BeforeEpoch"));
    }
}
