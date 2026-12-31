//! The dispatcher serves the built-in services first and the services an extension contributes at run time after.

use std::sync::Arc;

use connectrpc::{ConnectRpcService, Router};
use precision_api::{ApiDispatcher, ApiState, ProjectHandlers, TaskHandlers};
use precision_contract::precision::operation::v1::{GetTaskRequest, TaskServiceClient};
use precision_contract::precision::project::v1::{GetStatusRequest, ProjectServiceClient};
use precision_transport::LocalTransport;

use crate::support::{Harness, code_of};

/// A harness whose state serves only the services `build` registers.
fn state_of(
    harness: &Harness,
) -> Arc<ApiState<precision_store_redb::RedbStore, precision_version_control_gix::GixVersionControl>>
{
    Arc::new(ApiState::new(Arc::clone(harness.api.operations())))
}

#[tokio::test]
async fn a_service_an_extension_contributes_is_served_beside_the_built_in_ones() {
    let harness = Harness::new();
    let builtin = Router::new().add_service(Arc::new(TaskHandlers::new(state_of(&harness))));
    let extension = Router::new().add_service(Arc::new(ProjectHandlers::new(state_of(&harness))));
    let mut dispatcher = ApiDispatcher::new(builtin);
    dispatcher.contribute(Arc::new(extension));
    let transport = LocalTransport::in_process(ConnectRpcService::new(dispatcher));

    let status = ProjectServiceClient::new(transport.clone(), Harness::anonymous_config())
        .get_status(GetStatusRequest::default())
        .await;
    let task = TaskServiceClient::new(transport, Harness::anonymous_config())
        .get_task(GetTaskRequest {
            task_id: "task-unknown".to_owned(),
            ..GetTaskRequest::default()
        })
        .await;

    assert!(status.is_ok(), "{:?}", status.err());
    assert_eq!(code_of(task), connectrpc::ErrorCode::NotFound);
}

#[tokio::test]
async fn a_service_nobody_registered_is_unimplemented() {
    let harness = Harness::new();
    let builtin = Router::new().add_service(Arc::new(TaskHandlers::new(state_of(&harness))));
    let transport = LocalTransport::in_process(ConnectRpcService::new(ApiDispatcher::new(builtin)));

    let result = ProjectServiceClient::new(transport, Harness::anonymous_config())
        .get_status(GetStatusRequest::default())
        .await;

    assert_eq!(code_of(result), connectrpc::ErrorCode::Unimplemented);
}

#[tokio::test]
async fn a_built_in_service_is_never_taken_over_by_an_extension() {
    let harness = Harness::new();
    let other = Harness::new();
    // The built-in task service knows no task; the extension's runtime holds one under the same service name.
    let held = other
        .api
        .tasks()
        .submit("held", |_, _| Ok("{}".to_owned()))
        .unwrap();
    let builtin = Router::new().add_service(Arc::new(TaskHandlers::new(state_of(&harness))));
    let extension =
        Router::new().add_service(Arc::new(TaskHandlers::new(Arc::clone(other.api.state()))));
    let mut dispatcher = ApiDispatcher::new(builtin);
    dispatcher.contribute(Arc::new(extension));
    let transport = LocalTransport::in_process(ConnectRpcService::new(dispatcher));

    let result = TaskServiceClient::new(transport, Harness::anonymous_config())
        .get_task(GetTaskRequest {
            task_id: held.id().to_owned(),
            ..GetTaskRequest::default()
        })
        .await;

    assert_eq!(code_of(result), connectrpc::ErrorCode::NotFound);
}
