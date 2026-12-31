use std::future::Future;

use connectrpc::ConnectError;
use precision_contract::precision::operation::v1 as wire;
use precision_resource_bounds::ResourceBounds;

use crate::CallFailure;
use crate::constants::{DAEMON_LIST_CURSOR, OWN_LIST_CURSOR};
use crate::errors::ErrorCodes;
use crate::mapping::{PageSize, TaskMapping};
use crate::tasks::{TaskRuntime, TaskSnapshot};

/// A task operation, as a surface that holds tasks of its own has to answer it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskOperation {
    /// Reads one task.
    Get,
    /// Asks for the cancellation of one task.
    Cancel,
    /// Lists the tasks.
    List,
}

impl TaskOperation {
    /// The task operation the procedure `path` calls, `None` for any other.
    #[must_use]
    pub fn of(path: &str) -> Option<Self> {
        if path == wire::TASK_SERVICE_GET_TASK_SPEC.procedure {
            Some(Self::Get)
        } else if path == wire::TASK_SERVICE_CANCEL_TASK_SPEC.procedure {
            Some(Self::Cancel)
        } else if path == wire::TASK_SERVICE_LIST_TASKS_SPEC.procedure {
            Some(Self::List)
        } else {
            None
        }
    }
}

/// Where a page of a surface's listing starts.
///
/// A cursor names the list it resumes: the surface holds its own tasks and the daemon holds the others.
enum ListPlace<'a> {
    /// The tasks of the surface, after the one named.
    Own(Option<&'a str>),
    /// The tasks of the daemon, from the cursor of the daemon, `None` for its start.
    Daemon(Option<String>),
}

/// What the task operations answer about the tasks a surface holds itself, in the form the daemon answers.
///
/// The daemon follows the requests made under those tasks, and the surface alone holds their state.
/// The surface's snapshot of such a task stands in place of the daemon's.
#[derive(Debug, Clone, Copy)]
pub struct TaskAnswers;

impl TaskAnswers {
    /// The identifier a `task` or `task-cancel` request names, when it names one.
    #[must_use]
    pub fn named_task(body: &str) -> Option<String> {
        serde_json::from_str::<wire::GetTaskRequest>(body)
            .ok()
            .map(|request| request.task_id)
    }

    /// The answer of `task` and of `task-cancel` about `task`.
    ///
    /// # Errors
    ///
    /// An `internal` error when a time of the task cannot be written.
    pub fn about(task: &TaskSnapshot) -> Result<String, ConnectError> {
        let response = wire::GetTaskResponse {
            task: TaskMapping::task(task)
                .map_err(ErrorCodes::internal)?
                .into(),
            ..wire::GetTaskResponse::default()
        };
        serde_json::to_string(&response).map_err(ErrorCodes::internal)
    }

    /// The page of `tasks` that `body` asks of a surface holding the tasks of `own`, each as `shown` presents it.
    ///
    /// The tasks of `own` come first, in pages of their own, then the daemon's others, to the end of its list.
    /// `daemon` asks the daemon for the page a request body names.
    /// A cursor this listing did not give is the daemon's to refuse.
    /// The inner error is the daemon's refusal.
    ///
    /// # Errors
    ///
    /// The refusal of a page size bound, or an `internal` error when a page cannot be read or written.
    pub async fn listed<Asked>(
        own: &TaskRuntime,
        body: &str,
        bounds: &ResourceBounds,
        shown: impl Fn(&TaskSnapshot) -> TaskSnapshot,
        daemon: impl Fn(String) -> Asked,
    ) -> Result<Result<String, CallFailure>, ConnectError>
    where
        Asked: Future<Output = Result<String, CallFailure>>,
    {
        let cursor = serde_json::from_str::<wire::ListTasksRequest>(body)
            .ok()
            .and_then(|request| request.cursor);
        let Some(place) = Self::place(own, cursor.as_deref()) else {
            return Ok(daemon(body.to_owned()).await);
        };
        let page = match place {
            ListPlace::Daemon(from) => match Self::daemon_page(own, from, &daemon).await? {
                Ok(page) => page,
                Err(refused) => return Ok(Err(refused)),
            },
            ListPlace::Own(after) => {
                let limit = PageSize::coerce(0, bounds)?;
                let (tasks, more) = own.list(after, limit)?;
                // The daemon's list is walked from its start once the surface's own is over.
                let others = match more {
                    Some(_) => None,
                    None => match Self::daemon_page(own, None, &daemon).await? {
                        Ok(page) => Some(page),
                        Err(refused) => return Ok(Err(refused)),
                    },
                };
                match others {
                    Some(others) if after.is_none() && tasks.is_empty() => others,
                    others => wire::ListTasksResponse {
                        tasks: tasks
                            .iter()
                            .map(|task| TaskMapping::task(&shown(task)))
                            .collect::<Result<_, _>>()
                            .map_err(ErrorCodes::internal)?,
                        next_cursor: more.map(|last| format!("{OWN_LIST_CURSOR}{last}")).or_else(
                            || {
                                others
                                    .filter(|others| !others.tasks.is_empty())
                                    .map(|_| DAEMON_LIST_CURSOR.to_owned())
                            },
                        ),
                        ..wire::ListTasksResponse::default()
                    },
                }
            }
        };
        Ok(Ok(
            serde_json::to_string(&page).map_err(ErrorCodes::internal)?
        ))
    }

    /// The place `cursor` names, `None` for a cursor this listing did not give.
    fn place<'a>(own: &TaskRuntime, cursor: Option<&'a str>) -> Option<ListPlace<'a>> {
        let Some(cursor) = cursor else {
            return Some(ListPlace::Own(None));
        };
        if let Some(from) = cursor.strip_prefix(DAEMON_LIST_CURSOR) {
            return Some(ListPlace::Daemon(
                (!from.is_empty()).then(|| from.to_owned()),
            ));
        }
        cursor
            .strip_prefix(OWN_LIST_CURSOR)
            .filter(|last| own.get(last).is_some())
            .map(|last| ListPlace::Own(Some(last)))
    }

    /// The next page of the daemon with a task not in `own`, or its last, its cursor resuming the daemon's list.
    async fn daemon_page<Asked>(
        own: &TaskRuntime,
        mut from: Option<String>,
        daemon: &impl Fn(String) -> Asked,
    ) -> Result<Result<wire::ListTasksResponse, CallFailure>, ConnectError>
    where
        Asked: Future<Output = Result<String, CallFailure>>,
    {
        loop {
            let request = wire::ListTasksRequest {
                cursor: from,
                ..wire::ListTasksRequest::default()
            };
            let asked = serde_json::to_string(&request).map_err(ErrorCodes::internal)?;
            let answer = match daemon(asked).await {
                Ok(answer) => answer,
                Err(refused) => return Ok(Err(refused)),
            };
            let mut page: wire::ListTasksResponse =
                serde_json::from_str(&answer).map_err(ErrorCodes::internal)?;
            page.tasks.retain(|task| own.get(&task.task_id).is_none());
            if !page.tasks.is_empty() || page.next_cursor.is_none() {
                page.next_cursor = page
                    .next_cursor
                    .map(|next| format!("{DAEMON_LIST_CURSOR}{next}"));
                return Ok(Ok(page));
            }
            from = page.next_cursor;
        }
    }
}
