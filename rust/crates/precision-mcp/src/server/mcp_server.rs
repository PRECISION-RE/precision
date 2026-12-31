use std::future::Future;
use std::sync::Arc;

use precision_api::{TaskOperation, TaskTransport};
use precision_attribution::AttributionRecord;
use precision_resource_bounds::ResourceBounds;
use precision_transport::LocalTransport;
use rmcp::ErrorData as McpError;
use rmcp::ServerHandler;
use rmcp::model::{
    CallToolRequestMethod, CallToolRequestParams, CallToolResponse, CancelTaskMethod,
    CancelTaskParams, ConstString, CustomRequest, CustomResult, DiscoverRequestMethod, ErrorCode,
    GetTaskMethod, GetTaskParams, GetTaskResult, Implementation, InitializeResultMethod,
    ListToolsRequestMethod, ListToolsResult, PaginatedRequestParams, PingRequestMethod,
    ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{MaybeSendFuture, RequestContext, RoleServer};
use serde_json::Value;

use super::budgeted_call::BudgetedCall;
use super::call_outcome::CallOutcome;
use super::session_tasks::SessionTasks;
use crate::attribution::AttributionMeta;
use crate::catalog::{CatalogTool, ToolCatalog};
use crate::constants::{SERVER_INSTRUCTIONS, SERVER_NAME};

/// The methods the server answers: a request for one of them that reaches it undecoded has wrong parameters.
const ANSWERED_METHODS: &[&str] = &[
    <CallToolRequestMethod as ConstString>::VALUE,
    <CancelTaskMethod as ConstString>::VALUE,
    <DiscoverRequestMethod as ConstString>::VALUE,
    <GetTaskMethod as ConstString>::VALUE,
    <InitializeResultMethod as ConstString>::VALUE,
    <ListToolsRequestMethod as ConstString>::VALUE,
    <PingRequestMethod as ConstString>::VALUE,
];

/// The MCP server of the daemon.
///
/// Every tool call goes through the handlers of the API over the transport, as `ProtoJSON`.
/// The attribution is in the headers, so the answer is the one the command line gets.
/// A long operation runs as a task when the client declares the tasks extension.
/// The tasks live in the server.
/// It has the daemon follow their calls, answers the task tools about them and cancels them as the session ends.
#[derive(Debug, Clone)]
pub struct McpServer {
    catalog: Arc<ToolCatalog>,
    transport: LocalTransport,
    defaults: AttributionRecord,
    bounds: ResourceBounds,
    session: Arc<SessionTasks>,
    version: String,
}

#[bon::bon]
impl McpServer {
    /// A server that offers the tools of `catalog` and calls the handlers over `transport`.
    /// It attributes the calls to `defaults` unless a request states otherwise.
    #[must_use]
    #[builder]
    pub fn new(
        catalog: ToolCatalog,
        transport: LocalTransport,
        defaults: AttributionRecord,
        #[builder(default)] bounds: ResourceBounds,
        version: impl Into<String>,
    ) -> Self {
        let session = Arc::new(SessionTasks::new(
            transport.clone(),
            defaults.clone(),
            bounds,
        ));
        Self {
            catalog: Arc::new(catalog),
            transport,
            defaults,
            bounds,
            session,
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
            return Ok(CallToolResponse::Task(
                self.session.start(entry, who, body)?,
            ));
        }
        let transport = TaskTransport::new(self.transport.clone(), None);
        let call = BudgetedCall {
            entry,
            transport: &transport,
            who: &who,
            bounds: &self.bounds,
            cancellation: None,
        };
        let result = match TaskOperation::of(&entry.operation().path()) {
            Some(operation) => self.session.answer(operation, &call, &body).await?,
            None => call
                .answer(&body)
                .await
                .unwrap_or_else(CallOutcome::cancelled),
        };
        Ok(CallToolResponse::Complete(result))
    }

    fn get_task(
        &self,
        request: GetTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<GetTaskResult, McpError>> + MaybeSendFuture + '_ {
        std::future::ready(self.session.state(&request.task_id))
    }

    fn cancel_task(
        &self,
        request: CancelTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<(), McpError>> + MaybeSendFuture + '_ {
        std::future::ready(self.session.cancel(&request.task_id).map(|_snapshot| ()))
    }

    fn on_custom_request(
        &self,
        request: CustomRequest,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CustomResult, McpError>> + MaybeSendFuture + '_ {
        let method = request.method;
        let refusal = if ANSWERED_METHODS.contains(&method.as_str()) {
            McpError::invalid_params(format!("invalid parameters for {method}"), None)
        } else {
            McpError::new(ErrorCode::METHOD_NOT_FOUND, method, None)
        };
        std::future::ready(Err(refusal))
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
