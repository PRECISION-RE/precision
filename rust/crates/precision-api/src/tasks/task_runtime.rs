use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Instant, SystemTime};

use connectrpc::{ConnectError, ErrorCode};

use crate::errors::ErrorCodes;

use super::task_snapshot::TaskSnapshot;
use super::task_status::TaskStatus;
use crate::constants::{MAX_TASKS, TASK_ID_PREFIX, TASK_IDENTIFIER_BYTES, TASK_TIME_TO_LIVE};

/// What the runtime keeps of one task.
#[derive(Debug)]
struct Record {
    snapshot: TaskSnapshot,
    ended_at: Option<Instant>,
}

/// The tasks in creation order, found by identifier.
#[derive(Debug, Default)]
struct Table {
    order: Vec<String>,
    records: BTreeMap<String, Record>,
}

/// The long operations the daemon runs as tasks.
///
/// A task runs its work on a thread of its own and is followed by its identifier: a client reads its status, its
/// result once it completed, or cancels it. An ended task is kept for the time to live and then forgotten. The
/// runtime needs no asynchronous runtime, so any surface can start a task.
#[derive(Debug, Clone, Default)]
pub struct TaskRuntime {
    table: Arc<Mutex<Table>>,
}

impl TaskRuntime {
    /// A runtime that runs no task yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a task that runs `work` and returns it as it stands: working.
    ///
    /// `work` returns the response of the operation as `ProtoJSON` text, or the error that failed it.
    ///
    /// # Errors
    ///
    /// A `resource_exhausted` error when the runtime holds the most tasks it keeps, and an `internal` error when
    /// the thread cannot start or the system gives no random bytes.
    pub fn submit(
        &self,
        message: &str,
        work: impl FnOnce() -> Result<String, ConnectError> + Send + 'static,
    ) -> Result<TaskSnapshot, ConnectError> {
        let id = Self::new_id()?;
        let now = SystemTime::now();
        let snapshot = TaskSnapshot::builder()
            .id(id.clone())
            .status(TaskStatus::Working)
            .message(message.to_owned())
            .created_at(now)
            .updated_at(now)
            .build();
        {
            let mut table = self.lock();
            Self::purge(&mut table);
            if table.records.len() >= MAX_TASKS {
                return Err(ConnectError::new(
                    ErrorCode::ResourceExhausted,
                    format!("the daemon already keeps {MAX_TASKS} tasks"),
                ));
            }
            table.order.push(id.clone());
            table.records.insert(
                id.clone(),
                Record {
                    snapshot: snapshot.clone(),
                    ended_at: None,
                },
            );
        }
        let runtime = self.clone();
        let task_id = id.clone();
        thread::Builder::new()
            .name("precision-task".to_owned())
            .spawn(move || {
                let outcome = catch_unwind(AssertUnwindSafe(work));
                runtime.finish(&task_id, outcome);
            })
            .map_err(|error| {
                self.finish_failed(&id, "the task could not start");
                ErrorCodes::internal(error)
            })?;
        Ok(snapshot)
    }

    /// The task with the identifier `id`, `None` when the runtime holds none.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<TaskSnapshot> {
        let mut table = self.lock();
        Self::purge(&mut table);
        table.records.get(id).map(|record| record.snapshot.clone())
    }

    /// Cancels the task with the identifier `id`, which has no effect on a task that ended.
    ///
    /// # Errors
    ///
    /// A `not_found` error when the runtime holds no such task.
    pub fn cancel(&self, id: &str) -> Result<TaskSnapshot, ConnectError> {
        let mut table = self.lock();
        Self::purge(&mut table);
        let record = table.records.get_mut(id).ok_or_else(|| Self::unknown(id))?;
        if !record.snapshot.status().is_final() {
            record.snapshot = Self::changed(
                &record.snapshot,
                TaskStatus::Cancelled,
                "cancelled by the client",
                None,
            );
            record.ended_at = Some(Instant::now());
        }
        Ok(record.snapshot.clone())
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

    /// Records how the work of a task ended, unless the task was cancelled meanwhile.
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
            Ok(Ok(result)) => Self::changed(
                &record.snapshot,
                TaskStatus::Completed,
                "completed",
                Some(result),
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
    }

    fn finish_failed(&self, id: &str, message: &str) {
        let mut table = self.lock();
        if let Some(record) = table.records.get_mut(id) {
            record.snapshot = Self::changed(&record.snapshot, TaskStatus::Failed, message, None);
            record.ended_at = Some(Instant::now());
        }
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

    fn unknown(id: &str) -> ConnectError {
        ConnectError::new(
            ErrorCode::NotFound,
            format!("the daemon knows no task {id:?}"),
        )
    }

    fn lock(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
