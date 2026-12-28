//! The tasks of the long operations: started by the runtime, followed, cancelled and listed through the API.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use connectrpc::{ConnectError, ErrorCode};
use precision_contract::precision::operation::v1::{
    CancelTaskRequest, GetTaskRequest, ListTasksRequest, TaskStatus,
};

use crate::support::{Harness, code_of};

fn get(task_id: &str) -> GetTaskRequest {
    GetTaskRequest {
        task_id: task_id.to_owned(),
        ..GetTaskRequest::default()
    }
}

async fn status_of(harness: &Harness, task_id: &str) -> Option<TaskStatus> {
    harness
        .tasks()
        .get_task(get(task_id))
        .await
        .unwrap()
        .into_owned()
        .task
        .status
        .as_known()
}

async fn wait_for(harness: &Harness, task_id: &str, wanted: TaskStatus) {
    let started = Instant::now();
    while status_of(harness, task_id).await != Some(wanted) {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the task did not reach {wanted:?}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn a_task_completes_with_the_result_the_work_returned() {
    let harness = Harness::new();
    let task = harness
        .api
        .tasks()
        .submit("loading", || Ok(r#"{"input":"abc"}"#.to_owned()))
        .unwrap();

    wait_for(&harness, task.id(), TaskStatus::TASK_STATUS_COMPLETED).await;

    let read = harness
        .tasks()
        .get_task(get(task.id()))
        .await
        .unwrap()
        .into_owned()
        .task;
    assert_eq!(read.result_json.as_deref(), Some(r#"{"input":"abc"}"#));
    assert_eq!(read.task_id, task.id());
    assert!(read.created_at.ends_with('Z') && read.created_at.contains('T'));
    assert!(read.ttl_ms.is_some() && read.poll_interval_ms.is_some());
}

#[tokio::test]
async fn a_task_whose_work_fails_ends_failed_with_the_message_of_the_error() {
    let harness = Harness::new();
    let task = harness
        .api
        .tasks()
        .submit("failing", || {
            Err(ConnectError::new(
                ErrorCode::InvalidArgument,
                "the input is refused",
            ))
        })
        .unwrap();

    wait_for(&harness, task.id(), TaskStatus::TASK_STATUS_FAILED).await;

    let read = harness
        .tasks()
        .get_task(get(task.id()))
        .await
        .unwrap()
        .into_owned()
        .task;
    assert_eq!(read.status_message, "the input is refused");
    assert_eq!(read.result_json, None);
}

#[tokio::test]
async fn a_task_whose_work_panics_fails_alone_and_the_runtime_goes_on() {
    let harness = Harness::new();
    let panicking = harness
        .api
        .tasks()
        .submit("panicking", || panic!("the work panics on purpose"))
        .unwrap();
    wait_for(&harness, panicking.id(), TaskStatus::TASK_STATUS_FAILED).await;

    let next = harness
        .api
        .tasks()
        .submit("next", || Ok("{}".to_owned()))
        .unwrap();

    wait_for(&harness, next.id(), TaskStatus::TASK_STATUS_COMPLETED).await;
}

#[tokio::test]
async fn cancelling_a_working_task_ends_it_and_discards_the_late_result() {
    let harness = Harness::new();
    let (release, gate) = mpsc::channel::<()>();
    let task = harness
        .api
        .tasks()
        .submit("waiting", move || {
            gate.recv().ok();
            Ok("{}".to_owned())
        })
        .unwrap();
    assert_eq!(
        status_of(&harness, task.id()).await,
        Some(TaskStatus::TASK_STATUS_WORKING)
    );

    let cancelled = harness
        .tasks()
        .cancel_task(CancelTaskRequest {
            task_id: task.id().to_owned(),
            ..CancelTaskRequest::default()
        })
        .await
        .unwrap()
        .into_owned()
        .task;
    release.send(()).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;

    assert_eq!(
        cancelled.status.as_known(),
        Some(TaskStatus::TASK_STATUS_CANCELLED)
    );
    assert_eq!(
        status_of(&harness, task.id()).await,
        Some(TaskStatus::TASK_STATUS_CANCELLED)
    );
    let read = harness
        .tasks()
        .get_task(get(task.id()))
        .await
        .unwrap()
        .into_owned()
        .task;
    assert_eq!(read.result_json, None);
}

#[tokio::test]
async fn cancelling_a_task_that_ended_changes_nothing() {
    let harness = Harness::new();
    let task = harness
        .api
        .tasks()
        .submit("quick", || Ok("{}".to_owned()))
        .unwrap();
    wait_for(&harness, task.id(), TaskStatus::TASK_STATUS_COMPLETED).await;

    let after = harness
        .tasks()
        .cancel_task(CancelTaskRequest {
            task_id: task.id().to_owned(),
            ..CancelTaskRequest::default()
        })
        .await
        .unwrap()
        .into_owned()
        .task;

    assert_eq!(
        after.status.as_known(),
        Some(TaskStatus::TASK_STATUS_COMPLETED)
    );
}

#[tokio::test]
async fn a_task_the_daemon_does_not_know_is_not_found_and_an_empty_identifier_is_refused() {
    let harness = Harness::new();

    let unknown = harness.tasks().get_task(get("task-unknown")).await;
    let cancel = harness
        .tasks()
        .cancel_task(CancelTaskRequest {
            task_id: "task-unknown".to_owned(),
            ..CancelTaskRequest::default()
        })
        .await;
    let empty = harness.tasks().get_task(get("")).await;

    assert_eq!(code_of(unknown), ErrorCode::NotFound);
    assert_eq!(code_of(cancel), ErrorCode::NotFound);
    assert_eq!(code_of(empty), ErrorCode::InvalidArgument);
}

#[tokio::test]
async fn the_tasks_are_listed_in_the_order_they_were_started_with_a_cursor() {
    let harness = Harness::new();
    let first = harness
        .api
        .tasks()
        .submit("first", || Ok("{}".to_owned()))
        .unwrap();
    let second = harness
        .api
        .tasks()
        .submit("second", || Ok("{}".to_owned()))
        .unwrap();

    let page = harness
        .tasks()
        .list_tasks(ListTasksRequest::default())
        .await
        .unwrap()
        .into_owned();
    let after_first = harness
        .tasks()
        .list_tasks(ListTasksRequest {
            cursor: Some(first.id().to_owned()),
            ..ListTasksRequest::default()
        })
        .await
        .unwrap()
        .into_owned();
    let bad_cursor = harness
        .tasks()
        .list_tasks(ListTasksRequest {
            cursor: Some("nothing".to_owned()),
            ..ListTasksRequest::default()
        })
        .await;

    let ids: Vec<&str> = page
        .tasks
        .iter()
        .map(|task| task.task_id.as_str())
        .collect();
    assert_eq!(ids, [first.id(), second.id()]);
    assert_eq!(page.next_cursor, None);
    assert_eq!(after_first.tasks.len(), 1);
    assert_eq!(after_first.tasks[0].task_id, second.id());
    assert_eq!(code_of(bad_cursor), ErrorCode::InvalidArgument);
}
