//! Names and sizes of the API.

/// Prefix of a task identifier.
pub(crate) const TASK_ID_PREFIX: &str = "task-";

use std::time::Duration;

/// Header that carries the client that makes a request.
pub const CLIENT_HEADER: &str = "precision-client";

/// Header that carries the author the client acts for.
pub const AUTHOR_HEADER: &str = "precision-author";

/// Header that carries the model a language model took part with.
pub const MODEL_HEADER: &str = "precision-model";

/// Header that carries who took the decision: `human` or `llm`.
pub const DECISION_ORIGIN_HEADER: &str = "precision-decision-origin";

/// Value of the decision origin header for a human decision.
pub const DECISION_ORIGIN_HUMAN: &str = "human";

/// Value of the decision origin header for a decision of a language model.
pub const DECISION_ORIGIN_LLM: &str = "llm";

/// Time the runtime keeps a task after it ended.
pub const TASK_TIME_TO_LIVE: Duration = Duration::from_secs(3600);

/// Time a client should wait between two polls of a task.
pub const TASK_POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Number of random bytes in the identifier of a task.
pub const TASK_IDENTIFIER_BYTES: usize = 16;

/// Most tasks the runtime keeps, running or ended.
pub const MAX_TASKS: usize = 1024;

/// Format of the text of a task time: RFC 3339 in UTC with millisecond precision.
pub const RFC3339_MILLISECOND_FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.3fZ";

/// Start of a cursor that resumes the tasks a surface holds itself.
pub(crate) const OWN_LIST_CURSOR: &str = "own:";

/// Start of a cursor that resumes the tasks of the daemon; alone, it names the start of that list.
pub(crate) const DAEMON_LIST_CURSOR: &str = "daemon:";

/// Header that states the task a request is made under, so that the daemon follows it and can cancel it.
pub const TASK_HEADER: &str = "precision-task";

/// What a call says that stopped for its cancellation.
pub const CANCELLED_CALL_MESSAGE: &str = "the call was cancelled before it changed the project";

/// What a working task says once its cancellation was asked for.
pub(crate) const TASK_CANCELLATION_REQUESTED: &str =
    "cancellation requested; the operation has not ended yet";

/// What a cancelled task says.
pub(crate) const TASK_CANCELLED: &str = "cancelled before it changed anything";

/// What a completed task says.
pub(crate) const TASK_COMPLETED: &str = "completed";

/// What a task says that completed although its cancellation was asked for.
pub(crate) const TASK_COMPLETED_AFTER_REQUEST: &str =
    "completed; the cancellation was asked for and did not stop the work";

/// Header that states the version of the Connect protocol.
pub const CONNECT_PROTOCOL_VERSION_HEADER: &str = "connect-protocol-version";

/// Version of the Connect protocol the requests state.
pub const CONNECT_PROTOCOL_VERSION: &str = "1";

/// Content type of a Connect request and response in JSON.
pub const JSON_CONTENT_TYPE: &str = "application/json";

/// Base of the requests: the authority is not looked at by a local server.
pub const REQUEST_BASE: &str = "http://localhost";

/// What the operator can do about a store this build refuses: the explicit lift, and what it keeps and discards.
///
/// One text on every surface: the refusal the maintenance daemon answers, the status that reports it and the
/// failure a command prints all carry it.
pub const STORE_LAYOUT_REMEDY: &str = "run `precision lift-store-layout` to discard the derived representation of this project; its journal and canonical tree are kept and every baseline it held becomes unavailable until confirmed";

/// The stable name of the refusal a holder answers when it met a refusal it could not classify.
pub const STORE_UNCLASSIFIED_KIND: &str = "unclassified";

/// The stable name of the refusal of a store whose lift left it unusable until it is reopened.
pub const STORE_REOPEN_KIND: &str = "store-reopen-required";

/// What happened to a store whose lift commit failed.
pub const STORE_REOPEN_EVIDENCE: &str = "the commit of the lift failed and whether it became durable is unknown; the store refuses further writes until it is reopened";

/// What the operator can do about a store whose lift commit failed: reopen it by restarting the process that holds it.
///
/// The process holds the one open store and hands it to the project, so reopening it in place would release it to
/// other processes between the close and the open; a restart reads what became durable and decides again.
pub const STORE_REOPEN_REMEDY: &str = "restart the process that holds the project's store; the open that follows reads what became durable and decides again, and `precision lift-store-layout` is needed only if the store is still refused";

/// What a failure says of a request that never left for the daemon.
pub const REQUEST_NOT_SENT: &str = "the request was not sent";

/// What to check when a request could have changed the project.
pub const CHECK_BEFORE_RETRY: &str = "A change may have been made. Check `status` and the affected data (`annotations` or `get-claims`) before retrying.";

/// What to check when the server completed a call but the answer exceeded a client limit.
pub const OVER_BUDGET_REMEDY: &str = "The operation completed. Check the project before repeating a change. For a read, offer more bytes up to api-response-size or raise that bound.";
