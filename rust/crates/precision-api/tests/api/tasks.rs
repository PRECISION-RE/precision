//! The tasks of the long operations: started by the runtime, followed, cancelled and listed through the API.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use connectrpc::{ConnectError, ErrorCode};
use precision_contract::precision::operation::v1::{
    CancelTaskRequest, GetTaskRequest, ListTasksRequest, Task, TaskStatus,
};
use precision_pass_host::commit_call_change;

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
        .submit("loading", |_, _| Ok(r#"{"input":"abc"}"#.to_owned()))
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
        .submit("failing", |_, _| {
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
        .submit("panicking", |_, _| panic!("the work panics on purpose"))
        .unwrap();
    wait_for(&harness, panicking.id(), TaskStatus::TASK_STATUS_FAILED).await;

    let next = harness
        .api
        .tasks()
        .submit("next", |_, _| Ok("{}".to_owned()))
        .unwrap();

    wait_for(&harness, next.id(), TaskStatus::TASK_STATUS_COMPLETED).await;
}

/// Asks the daemon to cancel the task and returns the task it answers.
async fn cancel(harness: &Harness, task_id: &str) -> Task {
    harness
        .tasks()
        .cancel_task(CancelTaskRequest {
            task_id: task_id.to_owned(),
            ..CancelTaskRequest::default()
        })
        .await
        .unwrap()
        .into_owned()
        .task
        .take()
        .unwrap()
}

async fn read(harness: &Harness, task_id: &str) -> Task {
    harness
        .tasks()
        .get_task(get(task_id))
        .await
        .unwrap()
        .into_owned()
        .task
        .take()
        .unwrap()
}

#[tokio::test]
async fn a_cancelled_task_stays_working_until_its_work_stops_and_then_is_cancelled() {
    let harness = Harness::new();
    let (release, gate) = mpsc::channel::<()>();
    let task = harness
        .api
        .tasks()
        .submit("waiting", move |_, cancellation| {
            gate.recv().ok();
            cancellation.enter(|| {
                if commit_call_change().is_break() {
                    return Err(ConnectError::canceled("stopped"));
                }
                Ok("{}".to_owned())
            })
        })
        .unwrap();

    let asked = cancel(&harness, task.id()).await;
    let asked_again = cancel(&harness, task.id()).await;

    assert_eq!(
        asked.status.as_known(),
        Some(TaskStatus::TASK_STATUS_WORKING)
    );
    assert!(
        asked.status_message.contains("cancellation requested"),
        "{}",
        asked.status_message
    );
    assert_eq!(asked_again.last_updated_at, asked.last_updated_at);
    release.send(()).unwrap();
    wait_for(&harness, task.id(), TaskStatus::TASK_STATUS_CANCELLED).await;
    assert_eq!(read(&harness, task.id()).await.result_json, None);
    let after = cancel(&harness, task.id()).await;
    assert_eq!(
        after.status.as_known(),
        Some(TaskStatus::TASK_STATUS_CANCELLED)
    );
}

#[tokio::test]
async fn a_task_cancelled_after_its_change_ends_completed_with_its_result() {
    let harness = Harness::new();
    let (changed, started) = mpsc::channel::<()>();
    let (release, gate) = mpsc::channel::<()>();
    let task = harness
        .api
        .tasks()
        .submit("changing", move |_, cancellation| {
            cancellation.enter(|| {
                assert!(commit_call_change().is_continue());
                changed.send(()).unwrap();
                gate.recv().ok();
                assert!(commit_call_change().is_continue());
                Ok(r#"{"input":"abc"}"#.to_owned())
            })
        })
        .unwrap();
    started.recv_timeout(Duration::from_secs(10)).unwrap();

    cancel(&harness, task.id()).await;
    release.send(()).unwrap();

    wait_for(&harness, task.id(), TaskStatus::TASK_STATUS_COMPLETED).await;
    let ended = read(&harness, task.id()).await;
    assert_eq!(ended.result_json.as_deref(), Some(r#"{"input":"abc"}"#));
    assert!(
        ended.status_message.contains("did not stop the work"),
        "{}",
        ended.status_message
    );
}

#[tokio::test]
async fn cancelling_a_task_that_ended_changes_nothing() {
    let harness = Harness::new();
    let task = harness
        .api
        .tasks()
        .submit("quick", |_, _| Ok("{}".to_owned()))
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
        .submit("first", |_, _| Ok("{}".to_owned()))
        .unwrap();
    let second = harness
        .api
        .tasks()
        .submit("second", |_, _| Ok("{}".to_owned()))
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
