use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Instant, SystemTime};

use connectrpc::{ConnectError, ErrorCode};
use precision_pass_host::Cancellation;

use crate::errors::ErrorCodes;

use super::followed_request::FollowedRequest;
use super::task_snapshot::TaskSnapshot;
use super::task_status::TaskStatus;
use crate::constants::{
    MAX_TASKS, TASK_CANCELLATION_REQUESTED, TASK_CANCELLED, TASK_COMPLETED,
    TASK_COMPLETED_AFTER_REQUEST, TASK_ID_PREFIX, TASK_IDENTIFIER_BYTES, TASK_TIME_TO_LIVE,
};

/// What the runtime keeps of one task.
#[derive(Debug)]
struct Record {
    snapshot: TaskSnapshot,
    ended_at: Option<Instant>,
    cancellation: Cancellation,
    /// The requests of a caller the task stands for; `None` for a task the runtime runs itself.
    following: Option<Following>,
}

/// The requests a followed task stands for.
#[derive(Debug, Default)]
struct Following {
    /// The requests that are not over.
    requests: usize,
    /// The message of the failure of the last request that answered, when it failed.
    failure: Option<String>,
}

/// The tasks in creation order, found by identifier.
#[derive(Debug, Default)]
struct Table {
    order: Vec<String>,
    records: BTreeMap<String, Record>,
}

#[derive(Debug, Default)]
struct Shared {
    table: Mutex<Table>,
    /// Signalled each time a task ends.
    ended: Condvar,
}

/// The long operations the daemon runs as tasks.
///
/// A task runs its work on a thread of its own and is followed by its identifier.
/// A client reads its status, reads its result once it completed, or asks for its cancellation.
/// The status says what happened.
/// A task stays working until its work stopped or ended, and ends cancelled only when the work changed nothing.
/// A task can also stand for the requests of a caller under its identifier, followed and not run here.
/// An ended task is kept for the time to live and then forgotten.
/// The runtime needs no asynchronous runtime, so any surface can start a task.
#[derive(Debug, Clone, Default)]
pub struct TaskRuntime {
    shared: Arc<Shared>,
}

impl TaskRuntime {
    /// A runtime that runs no task yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a task that runs `work` and returns it as it stands: working.
    ///
    /// `work` receives the identifier of the task and its cancellation.
    /// It returns the response of the operation as `ProtoJSON` text, or the error that failed it.
    /// Work that stopped for a cancellation, having changed nothing, returns a `canceled` error.
    ///
    /// # Errors
    ///
    /// A `resource_exhausted` error when the runtime holds the most tasks it keeps.
    /// An `internal` error when the thread cannot start or the system gives no random bytes.
    pub fn submit(
        &self,
        message: &str,
        work: impl FnOnce(&str, &Cancellation) -> Result<String, ConnectError> + Send + 'static,
    ) -> Result<TaskSnapshot, ConnectError> {
        let id = Self::new_id()?;
        let cancellation = Cancellation::new();
        let snapshot = {
            let mut table = self.lock();
            Self::purge(&mut table);
            if table.records.len() >= MAX_TASKS {
                return Err(ConnectError::new(
                    ErrorCode::ResourceExhausted,
                    format!("the daemon already keeps {MAX_TASKS} tasks"),
                ));
            }
            Self::insert(&mut table, &id, message, cancellation.clone(), None)
        };
        let runtime = self.clone();
        let task_id = id.clone();
        thread::Builder::new()
            .name("precision-task".to_owned())
            .spawn(move || {
                let outcome = catch_unwind(AssertUnwindSafe(|| work(&task_id, &cancellation)));
                runtime.finish(&task_id, outcome);
            })
            .map_err(|error| {
                self.finish_failed(&id, "the task could not start");
                ErrorCodes::internal(error)
            })?;
        Ok(snapshot)
    }

    /// Follows one request a caller makes under the task identifier `id`, saying `message` while it works.
    ///
    /// The requests made under one identifier share one task and one cancellation.
    /// `None` when the request runs unfollowed.
    /// That is so for an `id` that is no task identifier, or that names a task the runtime runs itself.
    /// It is so too when the runtime holds the most tasks it keeps and none of them ended.
    pub(crate) fn follow(&self, id: &str, message: &str) -> Option<FollowedRequest> {
        if !Self::is_id(id) {
            return None;
        }
        let mut table = self.lock();
        Self::purge(&mut table);
        if !table.records.contains_key(id) {
            if table.records.len() >= MAX_TASKS && !Self::forget_an_ended_request(&mut table) {
                tracing::warn!(
                    limit = MAX_TASKS,
                    "the runtime holds its most tasks: this request cannot be cancelled"
                );
                return None;
            }
            Self::insert(
                &mut table,
                id,
                message,
                Cancellation::new(),
                Some(Following::default()),
            );
        }
        let record = table.records.get_mut(id)?;
        let following = record.following.as_mut()?;
        following.requests += 1;
        record.ended_at = None;
        let shown = if record.cancellation.requested() {
            TASK_CANCELLATION_REQUESTED
        } else {
            message
        };
        record.snapshot = Self::changed(&record.snapshot, TaskStatus::Working, shown, None);
        Some(FollowedRequest::new(
            self.clone(),
            id.to_owned(),
            record.cancellation.clone(),
        ))
    }

    /// Forgets the oldest ended task that stands for requests, and says whether there was one.
    fn forget_an_ended_request(table: &mut Table) -> bool {
        let oldest = table.order.iter().position(|id| {
            table.records.get(id).is_some_and(|record| {
                record.following.is_some() && record.snapshot.status().is_final()
            })
        });
        let Some(position) = oldest else {
            return false;
        };
        let id = table.order.remove(position);
        table.records.remove(&id);
        true
    }

    /// Records the answer of a followed request: `failure` holds the message of a refusal.
    pub(crate) fn answered(&self, id: &str, failure: Option<String>) {
        let mut table = self.lock();
        if let Some(following) = table
            .records
            .get_mut(id)
            .and_then(|record| record.following.as_mut())
        {
            following.failure = failure;
        }
    }

    /// Records that a followed request is over: its answer is given or abandoned, and its work ended.
    pub(crate) fn released(&self, id: &str) {
        let mut table = self.lock();
        let Some(record) = table.records.get_mut(id) else {
            return;
        };
        let Some(following) = record.following.as_mut() else {
            return;
        };
        following.requests = following.requests.saturating_sub(1);
        if following.requests > 0 {
            return;
        }
        let failure = following.failure.clone();
        record.snapshot = if record.cancellation.stopped() {
            Self::changed(
                &record.snapshot,
                TaskStatus::Cancelled,
                TASK_CANCELLED,
                None,
            )
        } else if let Some(failure) = failure {
            Self::changed(&record.snapshot, TaskStatus::Failed, &failure, None)
        } else {
            Self::completed(record, None)
        };
        record.ended_at = Some(Instant::now());
        drop(table);
        self.shared.ended.notify_all();
    }

    /// The task with the identifier `id`, `None` when the runtime holds none.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<TaskSnapshot> {
        let mut table = self.lock();
        Self::purge(&mut table);
        table.records.get(id).map(|record| record.snapshot.clone())
    }

    /// Asks for the cancellation of the task with the identifier `id`.
    ///
    /// The task keeps working until its work stopped or ended, and says that the cancellation was asked for.
    /// Asking again, or asking a task that ended, changes nothing.
    ///
    /// # Errors
    ///
    /// A `not_found` error when the runtime holds no such task.
    pub fn cancel(&self, id: &str) -> Result<TaskSnapshot, ConnectError> {
        let mut table = self.lock();
        Self::purge(&mut table);
        let record = table.records.get_mut(id).ok_or_else(|| Self::unknown(id))?;
        Self::ask(record);
        Ok(record.snapshot.clone())
    }

    /// Asks for the cancellation of every task that has not ended and returns their identifiers.
    pub fn cancel_all(&self) -> Vec<String> {
        let mut table = self.lock();
        table
            .records
            .iter_mut()
            .filter(|(_, record)| !record.snapshot.status().is_final())
            .map(|(id, record)| {
                Self::ask(record);
                id.clone()
            })
            .collect()
    }

    /// Blocks the thread until no task of the runtime is working.
    pub fn wait_until_idle(&self) {
        let mut table = self.lock();
        while table
            .records
            .values()
            .any(|record| !record.snapshot.status().is_final())
        {
            table = self
                .shared
                .ended
                .wait(table)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// A page of at most `limit` tasks in creation order, after the task `cursor` names, with the cursor of the
    /// next page.
    ///
    /// # Errors
    ///
    /// An `invalid_argument` error when `cursor` names no task the runtime holds.
    pub fn list(
        &self,
        cursor: Option<&str>,
        limit: usize,
    ) -> Result<(Vec<TaskSnapshot>, Option<String>), ConnectError> {
        let mut table = self.lock();
        Self::purge(&mut table);
        let start = match cursor {
            None => 0,
            Some(after) => {
                table
                    .order
                    .iter()
                    .position(|id| id == after)
                    .ok_or_else(|| {
                        ConnectError::new(
                            ErrorCode::InvalidArgument,
                            format!("the cursor {after:?} names no task"),
                        )
                    })?
                    + 1
            }
        };
        let page: Vec<TaskSnapshot> = table
            .order
            .iter()
            .skip(start)
            .take(limit)
            .filter_map(|id| table.records.get(id))
            .map(|record| record.snapshot.clone())
            .collect();
        let more = table.order.len() > start + page.len();
        let next = more
            .then(|| page.last().map(|task| task.id().to_owned()))
            .flatten();
        Ok((page, next))
    }

    /// Records how the work of a task the runtime runs ended.
    fn finish(
        &self,
        id: &str,
        outcome: Result<Result<String, ConnectError>, Box<dyn std::any::Any + Send>>,
    ) {
        let mut table = self.lock();
        let Some(record) = table.records.get_mut(id) else {
            return;
        };
        if record.snapshot.status() != TaskStatus::Working {
            return;
        }
        record.snapshot = match outcome {
            Ok(Ok(result)) => Self::completed(record, Some(result)),
            Ok(Err(error)) if error.code == ErrorCode::Canceled => Self::changed(
                &record.snapshot,
                TaskStatus::Cancelled,
                TASK_CANCELLED,
                None,
            ),
            Ok(Err(error)) => Self::changed(
                &record.snapshot,
                TaskStatus::Failed,
                &error.message.unwrap_or_else(|| format!("{:?}", error.code)),
                None,
            ),
            Err(_panic) => Self::changed(
                &record.snapshot,
                TaskStatus::Failed,
                "the operation panicked",
                None,
            ),
        };
        record.ended_at = Some(Instant::now());
        drop(table);
        self.shared.ended.notify_all();
    }

    fn finish_failed(&self, id: &str, message: &str) {
        let mut table = self.lock();
        if let Some(record) = table.records.get_mut(id) {
            record.snapshot = Self::changed(&record.snapshot, TaskStatus::Failed, message, None);
            record.ended_at = Some(Instant::now());
        }
        drop(table);
        self.shared.ended.notify_all();
    }

    /// The working task of `record` asked to cancel; an ended one is left as it is.
    fn ask(record: &mut Record) {
        if record.snapshot.status().is_final() || record.cancellation.requested() {
            return;
        }
        record.cancellation.request();
        record.snapshot = Self::changed(
            &record.snapshot,
            TaskStatus::Working,
            TASK_CANCELLATION_REQUESTED,
            None,
        );
    }

    /// The task of `record` completed, saying so when a cancellation came too late to stop it.
    fn completed(record: &Record, result_json: Option<String>) -> TaskSnapshot {
        let message = if record.cancellation.requested() {
            TASK_COMPLETED_AFTER_REQUEST
        } else {
            TASK_COMPLETED
        };
        Self::changed(
            &record.snapshot,
            TaskStatus::Completed,
            message,
            result_json,
        )
    }

    /// Adds a working task to the table and returns it as it stands.
    fn insert(
        table: &mut Table,
        id: &str,
        message: &str,
        cancellation: Cancellation,
        following: Option<Following>,
    ) -> TaskSnapshot {
        let now = SystemTime::now();
        let snapshot = TaskSnapshot::builder()
            .id(id.to_owned())
            .status(TaskStatus::Working)
            .message(message.to_owned())
            .created_at(now)
            .updated_at(now)
            .build();
        table.order.push(id.to_owned());
        table.records.insert(
            id.to_owned(),
            Record {
                snapshot: snapshot.clone(),
                ended_at: None,
                cancellation,
                following,
            },
        );
        snapshot
    }

    fn changed(
        snapshot: &TaskSnapshot,
        status: TaskStatus,
        message: &str,
        result_json: Option<String>,
    ) -> TaskSnapshot {
        TaskSnapshot::builder()
            .id(snapshot.id().to_owned())
            .status(status)
            .message(message.to_owned())
            .created_at(snapshot.created_at())
            .updated_at(SystemTime::now())
            .maybe_result_json(result_json)
            .build()
    }

    /// Forgets the tasks that ended longer than the time to live ago.
    fn purge(table: &mut Table) {
        let expired: Vec<String> = table
            .records
            .iter()
            .filter(|(_, record)| {
                record
                    .ended_at
                    .is_some_and(|ended| ended.elapsed() >= TASK_TIME_TO_LIVE)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in &expired {
            table.records.remove(id);
        }
        table.order.retain(|id| table.records.contains_key(id));
    }

    fn new_id() -> Result<String, ConnectError> {
        let mut bytes = [0_u8; TASK_IDENTIFIER_BYTES];
        getrandom::fill(&mut bytes).map_err(ErrorCodes::internal)?;
        Ok(format!(
            "{TASK_ID_PREFIX}{}",
            base16ct::lower::encode_string(&bytes)
        ))
    }

    /// Whether `id` has the form of the identifiers [`Self::new_id`] makes.
    fn is_id(id: &str) -> bool {
        id.strip_prefix(TASK_ID_PREFIX).is_some_and(|digits| {
            digits.len() == TASK_IDENTIFIER_BYTES * 2
                && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
        })
    }

    fn unknown(id: &str) -> ConnectError {
        ConnectError::new(
            ErrorCode::NotFound,
            format!("the daemon knows no task {id:?}"),
        )
    }

    fn lock(&self) -> MutexGuard<'_, Table> {
        self.shared
            .table
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use connectrpc::ConnectError;
    use precision_pass_host::commit_call_change;

    use super::{TaskRuntime, TaskStatus};
    use crate::constants::MAX_TASKS;

    const ID: &str = "task-000102030405060708090a0b0c0d0e0f";

    fn status(runtime: &TaskRuntime) -> TaskStatus {
        runtime.get(ID).unwrap().status()
    }

    #[test]
    fn the_requests_of_one_identifier_are_one_task_until_the_last_is_over() {
        let runtime = TaskRuntime::new();
        let first = runtime.follow(ID, "LoadInput is running").unwrap();
        let second = runtime.follow(ID, "LoadInput is running").unwrap();

        drop(first);
        assert_eq!(status(&runtime), TaskStatus::Working);
        drop(second);
        assert_eq!(status(&runtime), TaskStatus::Completed);
        let again = runtime.follow(ID, "LoadInput is running").unwrap();
        assert_eq!(status(&runtime), TaskStatus::Working);
        again.answered::<()>(&Err(ConnectError::invalid_argument("refused")));
        drop(again);

        assert_eq!(status(&runtime), TaskStatus::Failed);
        assert_eq!(runtime.get(ID).unwrap().message(), "refused");
        assert_eq!(runtime.list(None, 10).unwrap().0.len(), 1);
    }

    #[test]
    fn a_full_table_forgets_an_ended_request_and_keeps_the_working_ones() {
        let runtime = TaskRuntime::new();
        let id = |number: usize| format!("task-{number:032x}");
        let held = runtime.follow(&id(0), "running").unwrap();
        for number in 1..MAX_TASKS {
            drop(runtime.follow(&id(number), "running").unwrap());
        }

        let next = runtime.follow(&id(MAX_TASKS), "running");

        assert!(next.is_some());
        assert!(runtime.get(&id(1)).is_none(), "the oldest ended one goes");
        assert!(runtime.get(&id(0)).is_some(), "a working one stays");
        drop(held);
    }

    #[test]
    fn a_followed_request_is_cancelled_only_when_its_work_stopped() {
        for stops in [true, false] {
            let runtime = TaskRuntime::new();
            let request = runtime.follow(ID, "LoadInput is running").unwrap();
            request.enter(|| {
                if !stops {
                    assert!(commit_call_change().is_continue());
                }
                runtime.cancel(ID).unwrap();
                assert_eq!(commit_call_change().is_break(), stops);
            });
            assert_eq!(status(&runtime), TaskStatus::Working);

            drop(request);

            let wanted = if stops {
                TaskStatus::Cancelled
            } else {
                TaskStatus::Completed
            };
            assert_eq!(status(&runtime), wanted);
        }
    }

    #[test]
    fn a_request_is_followed_only_under_a_task_identifier_of_a_caller() {
        let runtime = TaskRuntime::new();
        for other in ["", "task-", "task-000102030405060708090a0b0c0d0e0g", "0f"] {
            assert!(runtime.follow(other, "running").is_none(), "{other:?}");
        }
        let (release, gate) = mpsc::channel::<()>();
        let own = runtime
            .submit("running", move |_, _| {
                gate.recv().ok();
                Ok("{}".to_owned())
            })
            .unwrap();

        assert!(runtime.follow(own.id(), "running").is_none());
        release.send(()).unwrap();
    }

    #[test]
    fn every_task_is_asked_to_cancel_and_the_runtime_waits_for_its_end() {
        let runtime = TaskRuntime::new();
        let task = runtime
            .submit("running", |_, cancellation| {
                while !cancellation.requested() {
                    thread::sleep(Duration::from_millis(1));
                }
                Err(ConnectError::canceled("stopped"))
            })
            .unwrap();

        assert_eq!(runtime.cancel_all(), [task.id()]);
        runtime.wait_until_idle();

        assert_eq!(
            runtime.get(task.id()).unwrap().status(),
            TaskStatus::Cancelled
        );
        assert_eq!(runtime.cancel_all(), Vec::<String>::new());
    }
}
