//! A project, the API over it, the MCP server over the API and a client connected to the server in memory.

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use precision_api::{Api, RawCall};
use precision_attribution::AttributionRecord;
use precision_contract_projection::DescriptorModel;
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_fixtures::{ProjectDirectory, SMALL_IMAGE_TEXT_ADDRESS};
use precision_loader::{LoadError, LoadedImage, Loader};
use precision_loader_object::ObjectLoader;
use precision_mcp::{McpServer, ToolCatalog};
use precision_operations::{AnalysisParts, Operations, OperationsConfig};
use precision_pass_host::PassContext;
use precision_project::{OpenAuthority, OpenOptions, OpenOutcome, Project};
use precision_registry::OperationRegistry;
use precision_reproducibility::ArtifactIdentity;
use precision_resource_bounds::BoundDeclarations;
use precision_store_redb::RedbStore;
use precision_transport::LocalTransport;
use precision_version_control::CommitIdentity;
use precision_version_control_gix::GixVersionControl;
use rmcp::ServiceExt;
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, Implementation,
    JsonObject, RequestMetaObject,
};
use rmcp::service::{RoleClient, RunningService};
use serde_json::{Value, json};

pub(crate) use precision_fixtures::{human, llm};

/// How long a load waits at its gate for a test that never lets it go.
const GATE_PATIENCE: Duration = Duration::from_secs(20);

/// The client the tests drive the server with.
pub(crate) type TestClient = RunningService<RoleClient, ClientConfig>;

/// Everything a test needs: the directory of the project, the API, the server and a connected client.
pub(crate) struct Harness {
    pub(crate) directory: ProjectDirectory,
    pub(crate) api: Api<RedbStore, GixVersionControl>,
    pub(crate) client: TestClient,
    /// Ends when the server ends its session.
    pub(crate) server: tokio::task::JoinHandle<()>,
}

/// What a test holds of a load it can stop half-way.
pub(crate) struct LoadGate {
    /// Receives once a load reached the gate.
    pub(crate) arrived: mpsc::Receiver<()>,
    /// Lets the load waiting at the gate go on.
    pub(crate) release: mpsc::Sender<()>,
    /// Receives once that load left the loader.
    pub(crate) left: mpsc::Receiver<()>,
}

/// A loader that waits at its gate before it reads the image, so that a test acts while the load works.
#[derive(Debug)]
struct GatedLoader {
    arrived: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
    left: mpsc::Sender<()>,
}

impl Loader for GatedLoader {
    fn resource_declarations(&self) -> BoundDeclarations {
        ObjectLoader.resource_declarations()
    }

    fn load_in_context(
        &self,
        input: &[u8],
        context: &PassContext,
    ) -> Result<LoadedImage, LoadError> {
        self.arrived.send(()).ok();
        self.release
            .lock()
            .unwrap()
            .recv_timeout(GATE_PATIENCE)
            .ok();
        let loaded = ObjectLoader.load_in_context(input, context);
        self.left.send(()).ok();
        loaded
    }
}

impl Harness {
    /// A harness with the tasks extension whose loads wait at a gate.
    pub(crate) async fn with_gated_loader() -> (Self, LoadGate) {
        Self::with_gated_loader_bounded(precision_resource_bounds::ResourceBounds::default()).await
    }

    /// [`Self::with_gated_loader`] with the bounds of the daemon and of its server set to `bounds`.
    pub(crate) async fn with_gated_loader_bounded(
        bounds: precision_resource_bounds::ResourceBounds,
    ) -> (Self, LoadGate) {
        let (arrived, at_gate) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let (left, gone) = mpsc::channel();
        let parts = AnalysisParts::builder()
            .loader(Arc::new(GatedLoader {
                arrived,
                release: Mutex::new(gate),
                left,
            }))
            .primary_decoder(Arc::new(IcedDecoder))
            .secondary_decoder(Arc::new(YaxpeaxDecoder))
            .build();
        let harness = Self::build_over(true, human("mcp", "alice"), bounds, bounds, parts).await;
        let gate = LoadGate {
            arrived: at_gate,
            release,
            left: gone,
        };
        (harness, gate)
    }

    /// Another session over the daemon of the harness, its client declaring the tasks extension.
    pub(crate) async fn another_session(
        &self,
        bounds: precision_resource_bounds::ResourceBounds,
    ) -> TestClient {
        let server = McpServer::builder()
            .catalog(catalog())
            .transport(LocalTransport::in_process(self.api.service()))
            .defaults(human("mcp", "bob"))
            .bounds(bounds)
            .version("0.0.0")
            .build();
        let (server_transport, client_transport) = tokio::io::duplex(1 << 16);
        tokio::spawn(async move {
            let running = server.serve(server_transport).await.unwrap();
            running.waiting().await.unwrap();
        });
        ClientConfig::new(
            ClientCapabilities::builder().enable_tasks().build(),
            Implementation::from_build_env(),
        )
        .serve(client_transport)
        .await
        .unwrap()
    }

    /// A harness whose client does not declare the tasks extension.
    pub(crate) async fn new() -> Self {
        Self::build(false, human("mcp", "alice")).await
    }

    /// A harness whose client declares the tasks extension.
    pub(crate) async fn with_tasks() -> Self {
        Self::build(true, human("mcp", "alice")).await
    }

    /// A harness whose server attributes the calls to `defaults`.
    pub(crate) async fn attributed_to(defaults: AttributionRecord) -> Self {
        Self::build(false, defaults).await
    }

    /// A harness whose analysis parts are attested, so an analysis stores the report the queries answer from.
    pub(crate) async fn attested() -> Self {
        Self::attested_with_bounds(precision_resource_bounds::ResourceBounds::default()).await
    }

    /// The attested analysis path with an explicit bound on what its client can receive.
    pub(crate) async fn attested_with_bounds(
        bounds: precision_resource_bounds::ResourceBounds,
    ) -> Self {
        Self::build_with_parts(false, human("mcp", "alice"), bounds, attested_parts()).await
    }

    /// A harness with an independent MCP client response limit.
    pub(crate) async fn with_response_limit(tasks: bool, bytes: u64) -> Self {
        Self::build_with_bounds(
            tasks,
            human("mcp", "alice"),
            precision_resource_bounds::ResourceBounds::builder()
                .api_response_size_bytes(bytes)
                .build(),
        )
        .await
    }

    async fn build(tasks: bool, defaults: AttributionRecord) -> Self {
        Self::build_with_bounds(
            tasks,
            defaults,
            precision_resource_bounds::ResourceBounds::default(),
        )
        .await
    }

    async fn build_with_bounds(
        tasks: bool,
        defaults: AttributionRecord,
        bounds: precision_resource_bounds::ResourceBounds,
    ) -> Self {
        let parts = AnalysisParts::builder()
            .loader(Arc::new(ObjectLoader))
            .primary_decoder(Arc::new(IcedDecoder))
            .secondary_decoder(Arc::new(YaxpeaxDecoder))
            .build();
        Self::build_with_parts(tasks, defaults, bounds, parts).await
    }

    async fn build_with_parts(
        tasks: bool,
        defaults: AttributionRecord,
        bounds: precision_resource_bounds::ResourceBounds,
        parts: AnalysisParts,
    ) -> Self {
        let daemon = precision_resource_bounds::ResourceBounds::default();
        Self::build_over(tasks, defaults, bounds, daemon, parts).await
    }

    /// A harness whose server has the bounds `bounds` and whose daemon has the bounds `daemon`.
    async fn build_over(
        tasks: bool,
        defaults: AttributionRecord,
        bounds: precision_resource_bounds::ResourceBounds,
        daemon: precision_resource_bounds::ResourceBounds,
        parts: AnalysisParts,
    ) -> Self {
        let directory = ProjectDirectory::new();
        let options = OpenOptions::builder()
            .create(true)
            .identity(CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap())
            .build();
        let connector = GixVersionControl::open(directory.root()).unwrap();
        let authority = OpenAuthority::new(&options)
            .unwrap()
            .continue_value()
            .expect("test opening authority prepared");
        let memory = authority.memory();
        let std::ops::ControlFlow::Continue(OpenOutcome::Opened { project, .. }) =
            Project::<RedbStore, GixVersionControl>::open(
                directory.root(),
                connector,
                options,
                &memory,
                &|| authority.checkpoint(),
            )
            .unwrap()
        else {
            panic!("the project must open");
        };
        let std::ops::ControlFlow::Continue(operations) = Operations::builder()
            .project(*project)
            .parts(parts)
            .config(OperationsConfig::builder().bounds(daemon).build())
            .context(authority.context())
            .build()
            .unwrap()
        else {
            panic!("the operations construction stopped");
        };
        let operations = Arc::new(operations);
        let api = Api::new(operations);
        let session_server = McpServer::builder()
            .catalog(catalog())
            .transport(LocalTransport::in_process(api.service()))
            .defaults(defaults)
            .bounds(bounds)
            .version("0.0.0")
            .build();
        let (server_transport, client_transport) = tokio::io::duplex(1 << 16);
        let session = tokio::spawn(async move {
            let running = session_server.serve(server_transport).await.unwrap();
            running.waiting().await.unwrap();
        });
        let capabilities = if tasks {
            ClientCapabilities::builder().enable_tasks().build()
        } else {
            ClientCapabilities::builder().build()
        };
        let client = ClientConfig::new(capabilities, Implementation::from_build_env())
            .serve(client_transport)
            .await
            .unwrap();
        Self {
            directory,
            api,
            client,
            server: session,
        }
    }

    /// Another server over the API of the harness, for a test that writes its own lines to it.
    pub(crate) fn another_server(&self) -> McpServer {
        McpServer::builder()
            .catalog(catalog())
            .transport(LocalTransport::in_process(self.api.service()))
            .defaults(human("mcp", "alice"))
            .version("0.0.0")
            .build()
    }

    /// Complete original task result from the actual MCP task lifecycle.
    pub(crate) async fn completed_task(&self, task_id: String) -> JsonObject {
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let polled = self
                    .client
                    .peer()
                    .get_task(rmcp::model::GetTaskParams::new(task_id.clone()))
                    .await
                    .unwrap();
                if polled.task.status().is_terminal() {
                    let rmcp::model::TaskPayload::Completed { result } = polled.task.payload else {
                        panic!("the task must complete: {:?}", polled.task.payload)
                    };
                    return result;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the original MCP task must terminate")
    }

    /// Calls the tool `name` with `arguments`.
    pub(crate) async fn call(&self, name: &'static str, arguments: Value) -> CallToolResult {
        self.call_with(name, arguments, None).await
    }

    /// Calls the tool `name` with `arguments` and the `_meta` object `meta`.
    pub(crate) async fn call_with(
        &self,
        name: &'static str,
        arguments: Value,
        meta: Option<Value>,
    ) -> CallToolResult {
        let Value::Object(arguments) = arguments else {
            panic!("the arguments of a call are an object");
        };
        let mut params = CallToolRequestParams::new(name).with_arguments(arguments);
        if let Some(Value::Object(meta)) = meta {
            params.meta = Some(RequestMetaObject::from(meta));
        }
        self.client.call_tool(params).await.unwrap()
    }

    /// The answer of the handlers to `body` at `path`, as the command line gets it.
    pub(crate) async fn direct(&self, path: &str, body: &Value) -> String {
        RawCall::send(
            &LocalTransport::in_process(self.api.service()),
            &human("cli", "alice"),
            path,
            &body.to_string(),
        )
        .await
        .unwrap()
    }

    /// Loads the small image through the handlers and returns the identity of the input.
    pub(crate) async fn load_small_image(&self) -> String {
        let (path, identity) = self.directory.write_small_image("small.exe");
        self.direct(LOAD_PATH, &json!({ "path": path.to_string_lossy() }))
            .await;
        identity.to_string()
    }

    /// The text of every file of the entity tree of the project.
    pub(crate) fn entity_text(&self) -> String {
        entity_text(&self.directory.root().join("precision"))
    }
}

/// Analysis parts that attest the composition of this test.
fn attested_parts() -> AnalysisParts {
    let artifact = ArtifactIdentity::new("trusted-mcp-test-composition").unwrap();
    AnalysisParts::builder()
        .loader(Arc::new(ObjectLoader::attested(artifact.clone()).unwrap()))
        .primary_decoder(Arc::new(IcedDecoder::attested(artifact.clone()).unwrap()))
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .native_analysis_artifact(artifact)
        .build()
}

/// The catalog of the tools of the embedded contract.
pub(crate) fn catalog() -> ToolCatalog {
    ToolCatalog::builder()
        .registry(&registry())
        .model(&model())
        .build()
        .unwrap()
}

/// The registry of the embedded contract.
pub(crate) fn registry() -> OperationRegistry {
    OperationRegistry::embedded().unwrap()
}

/// The descriptor model of the embedded contract.
pub(crate) fn model() -> DescriptorModel {
    DescriptorModel::from_bytes(precision_contract::DESCRIPTOR_SET).unwrap()
}

/// The path of the method that loads an input.
pub(crate) const LOAD_PATH: &str = "/precision.analysis.v1.AnalysisService/LoadInput";

/// The path of the method that disassembles a section linearly.
pub(crate) const DISASSEMBLE_LINEAR_PATH: &str =
    "/precision.analysis.v1.AnalysisService/DisassembleLinear";

/// The element of the code of the small image, as the arguments of a tool state it.
pub(crate) fn element(input: &str) -> Value {
    json!({
        "input": input,
        "stage": "IMAGE_STAGE_RUNTIME_IMAGE",
        "address": SMALL_IMAGE_TEXT_ADDRESS.to_string(),
    })
}

/// The text of a result: the content blocks that are text, in order.
pub(crate) fn text_of(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|block| block.as_text().map(|text| text.text.clone()))
        .collect()
}

/// An object of the given members.
pub(crate) fn object(value: Value) -> JsonObject {
    let Value::Object(object) = value else {
        panic!("an object is expected");
    };
    object
}

fn entity_text(directory: &std::path::Path) -> String {
    let mut text = String::new();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return text;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            text.push_str(&entity_text(&path));
        } else {
            text.push_str(&std::fs::read_to_string(&path).unwrap());
        }
    }
    text
}
