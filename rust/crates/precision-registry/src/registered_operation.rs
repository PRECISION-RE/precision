use bon::Builder;
use precision_contract::precision::analysis::v1::ANALYSIS_SERVICE_ANALYZE_STATIC_SPEC;
use precision_contract_projection::{EffectClass, Idempotency, McpExposure, ResponseBudgetField};

/// One operation of the daemon with everything the surfaces need to offer it.
///
/// Built with [`RegisteredOperation::builder`].
#[derive(Debug, Clone, PartialEq, Eq, Builder)]
pub struct RegisteredOperation {
    service: String,
    method: String,
    request: String,
    response: String,
    effect: EffectClass,
    cli_name: String,
    mcp: McpExposure,
    long_running: bool,
    paged: bool,
    response_budget: Option<ResponseBudgetField>,
    idempotency: Idempotency,
    summary: Option<String>,
}

impl RegisteredOperation {
    /// Full name of the service that holds the method.
    #[must_use]
    pub fn service(&self) -> &str {
        &self.service
    }

    /// Name of the method.
    #[must_use]
    pub fn method(&self) -> &str {
        &self.method
    }

    /// Full name of the method: the service, a dot, the method.
    #[must_use]
    pub fn full_name(&self) -> String {
        format!("{}.{}", self.service, self.method)
    }

    /// Path of the method in a Connect or gRPC request: a slash, the service, a slash, the method.
    #[must_use]
    pub fn path(&self) -> String {
        format!("/{}/{}", self.service, self.method)
    }

    /// Full name of the request message.
    #[must_use]
    pub fn request(&self) -> &str {
        &self.request
    }

    /// Full name of the response message.
    #[must_use]
    pub fn response(&self) -> &str {
        &self.response
    }

    /// The logical effect declared by the wire contract.
    #[must_use]
    pub const fn effect(&self) -> EffectClass {
        self.effect
    }

    /// Whether a read can publish a reusable report to the project store.
    ///
    /// Before publishing, the operation can also write files for pending journal entries.
    /// The read itself adds no journal entry.
    /// The operation with this capability is identified by its generated procedure.
    #[must_use]
    pub fn caches_report(&self) -> bool {
        self.path() == ANALYSIS_SERVICE_ANALYZE_STATIC_SPEC.procedure
    }

    /// Whether the operation leaves project contents and the persistent cache unchanged.
    /// A pass may temporarily create and clear its in-flight record.
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.effect == EffectClass::Read && !self.caches_report()
    }

    /// Name of the command line subcommand.
    #[must_use]
    pub fn cli_name(&self) -> &str {
        &self.cli_name
    }

    /// Exposure through MCP.
    #[must_use]
    pub const fn mcp(&self) -> McpExposure {
        self.mcp
    }

    /// Whether the operation may run long enough to be offered as a task.
    #[must_use]
    pub const fn long_running(&self) -> bool {
        self.long_running
    }

    /// Whether the operation pages its response, by the AIP-158 fields of its request and response.
    #[must_use]
    pub const fn paged(&self) -> bool {
        self.paged
    }

    /// Independent response-byte offer and its actual `ProtoJSON` field spellings.
    #[must_use]
    pub fn response_budget(&self) -> Option<&ResponseBudgetField> {
        self.response_budget.as_ref()
    }

    /// Idempotency of the operation.
    #[must_use]
    pub const fn idempotency(&self) -> Idempotency {
        self.idempotency
    }

    /// The comment written before the method, when it has one.
    #[must_use]
    pub fn summary(&self) -> Option<&str> {
        self.summary.as_deref()
    }
}
