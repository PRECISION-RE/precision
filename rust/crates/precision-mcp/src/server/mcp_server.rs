use std::future::Future;
use std::sync::Arc;

use connectrpc::{ConnectError, ErrorCode};
use precision_api::TaskRuntime;
use precision_attribution::AttributionRecord;
use precision_resource_bounds::ResourceBounds;
use precision_transport::LocalTransport;
use rmcp::ErrorData as McpError;
use rmcp::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CancelTaskParams, CreateTaskResult, GetTaskParams,
    GetTaskResult, Implementation, ListToolsResult, PaginatedRequestParams, ServerCapabilities,
    ServerConfig, Tool,
};
use rmcp::service::{MaybeSendFuture, RequestContext, RoleServer};
use serde_json::Value;
use tokio::runtime::Handle;

use super::budgeted_call::BudgetedCall;
use super::task_view::TaskView;
use crate::attribution::AttributionMeta;
use crate::catalog::{CatalogTool, ToolCatalog};
use crate::constants::{SERVER_INSTRUCTIONS, SERVER_NAME};

/// The MCP server of the daemon.
///
/// Every tool call goes through the handlers of the API over the transport, as `ProtoJSON` with the attribution
/// in the headers, so the answer is the one the command line gets. A long operation runs as a task when the client
/// declares the tasks extension; the tasks live in the server, which polls the daemon on their behalf.
#[derive(Debug, Clone)]
pub struct McpServer {
    catalog: Arc<ToolCatalog>,
    transport: LocalTransport,
    defaults: AttributionRecord,
    bounds: ResourceBounds,
    tasks: TaskRuntime,
    version: String,
}

#[bon::bon]
impl McpServer {
    /// A server that offers the tools of `catalog`, calls the handlers over `transport`, and attributes the calls
    /// to `defaults` unless a request states otherwise.
    #[must_use]
    #[builder]
    pub fn new(
        catalog: ToolCatalog,
        transport: LocalTransport,
        defaults: AttributionRecord,
        #[builder(default)] bounds: ResourceBounds,
        version: impl Into<String>,
    ) -> Self {
        Self {
            catalog: Arc::new(catalog),
            transport,
            defaults,
            bounds,
            tasks: TaskRuntime::new(),
            version: version.into(),
        }
    }

    /// The tools the server offers.
    #[must_use]
    pub fn catalog(&self) -> &ToolCatalog {
        &self.catalog
    }

    fn arguments_text(request: &CallToolRequestParams) -> Result<String, McpError> {
        let arguments = request.arguments.clone().unwrap_or_default();
        serde_json::to_string(&Value::Object(arguments))
            .map_err(|error| McpError::invalid_params(error.to_string(), None))
    }

    fn attribution(
        &self,
        context: &RequestContext<RoleServer>,
    ) -> Result<AttributionRecord, McpError> {
        AttributionMeta::resolve(&self.defaults, &context.meta.0.0)
            .map_err(|error| McpError::invalid_params(error.to_string(), None))
    }

    fn lookup(&self, name: &str) -> Result<&CatalogTool, McpError> {
        self.catalog
            .find(name)
            .ok_or_else(|| McpError::invalid_params(format!("no tool is named {name:?}"), None))
    }

    fn task_state(&self, id: &str) -> Result<GetTaskResult, McpError> {
        let snapshot = self
            .tasks
            .get(id)
            .ok_or_else(|| McpError::invalid_params(format!("no task is named {id:?}"), None))?;
        let detailed = TaskView::detailed(&snapshot)
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        Ok(GetTaskResult::new(detailed))
    }

    /// Starts the call as a task and returns the seed of the task.
    fn start_task(
        &self,
        entry: &CatalogTool,
        who: AttributionRecord,
        body: String,
    ) -> Result<CreateTaskResult, McpError> {
        let transport = self.transport.clone();
        let bounds = self.bounds;
        let entry = entry.clone();
        let handle = Handle::current();
        let message = format!("{} is running", entry.tool().name);
        let snapshot = self
            .tasks
            .submit(&message, move || {
                let call = BudgetedCall {
                    entry: &entry,
                    transport: &transport,
                    who: &who,
                    bounds: &bounds,
                };
                let result = handle.block_on(call.answer(&body));
                serde_json::to_string(&result).map_err(|error| {
                    ConnectError::new(
                        ErrorCode::Internal,
                        format!("the result of the call cannot be written: {error}"),
                    )
                })
            })
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        let seed = TaskView::seed(&snapshot)
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        Ok(CreateTaskResult::new(seed))
    }
}

impl ServerHandler for McpServer {
    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, McpError>> + MaybeSendFuture + '_ {
        std::future::ready(Ok(ListToolsResult::with_all_items(self.catalog.tools())))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.catalog.find(name).map(|entry| entry.tool().clone())
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let entry = self.lookup(&request.name)?;
        let who = self.attribution(&context)?;
        let body = Self::arguments_text(&request)?;
        let as_task = entry.operation().long_running()
            && context
                .client_capabilities()
                .is_some_and(|capabilities| capabilities.supports_tasks());
        if as_task {
            return Ok(CallToolResponse::Task(self.start_task(entry, who, body)?));
        }
        let call = BudgetedCall {
            entry,
            transport: &self.transport,
            who: &who,
            bounds: &self.bounds,
        };
        Ok(CallToolResponse::Complete(call.answer(&body).await))
    }

    fn get_task(
        &self,
        request: GetTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<GetTaskResult, McpError>> + MaybeSendFuture + '_ {
        std::future::ready(self.task_state(&request.task_id))
    }

    fn cancel_task(
        &self,
        request: CancelTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<(), McpError>> + MaybeSendFuture + '_ {
        std::future::ready(
            self.tasks
                .cancel(&request.task_id)
                .map(|_snapshot| ())
                .map_err(|error| McpError::invalid_params(error.to_string(), None)),
        )
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_tasks()
                .build(),
        )
        .with_server_info(Implementation::new(SERVER_NAME, self.version.clone()))
        .with_instructions(SERVER_INSTRUCTIONS)
    }
}
