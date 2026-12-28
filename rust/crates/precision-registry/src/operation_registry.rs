use std::collections::BTreeMap;

use precision_contract_projection::{DescriptorModel, EffectClass, GuardrailChecker, McpExposure};

use crate::error::RegistryError;
use crate::registered_operation::RegisteredOperation;

/// Every operation of the contract, in the order of the descriptor set, with lookups by the names the surfaces use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationRegistry {
    operations: Vec<RegisteredOperation>,
    by_cli_name: BTreeMap<String, usize>,
    by_full_name: BTreeMap<String, usize>,
    by_path: BTreeMap<String, usize>,
}

impl OperationRegistry {
    /// The registry of the contract this build embeds.
    ///
    /// # Errors
    ///
    /// [`RegistryError`] when the embedded descriptor set cannot be read or breaks a guardrail; the build script
    /// refuses such a contract, so this signals a corrupted build.
    pub fn embedded() -> Result<Self, RegistryError> {
        Self::from_descriptor_set(precision_contract::DESCRIPTOR_SET)
    }

    /// The registry of the contract compiled to `bytes`.
    ///
    /// # Errors
    ///
    /// [`RegistryError::Descriptor`] when `bytes` is not a readable descriptor set;
    /// [`RegistryError::Guardrails`] when the contract breaks a guardrail, which would leave an operation without
    /// metadata or two operations on one command line name.
    pub fn from_descriptor_set(bytes: &[u8]) -> Result<Self, RegistryError> {
        let model = DescriptorModel::from_bytes(bytes)?;
        let report = GuardrailChecker::check(&model)?;
        if !report.is_clean() {
            return Err(RegistryError::Guardrails(report));
        }
        let mut registry = Self {
            operations: Vec::new(),
            by_cli_name: BTreeMap::new(),
            by_full_name: BTreeMap::new(),
            by_path: BTreeMap::new(),
        };
        for operation in model.operations()? {
            let options = operation
                .options()
                .ok_or_else(|| RegistryError::MissingOptions {
                    method: operation.full_name(),
                })?;
            let summary = model
                .documentation(&operation.full_name())
                .map(str::to_owned);
            let registered = RegisteredOperation::builder()
                .service(operation.service().to_owned())
                .method(operation.method().to_owned())
                .request(operation.input().to_owned())
                .response(operation.output().to_owned())
                .effect(options.effect())
                .cli_name(options.cli_name().to_owned())
                .mcp(options.mcp())
                .long_running(options.long_running())
                .paged(model.is_paged(&operation))
                .maybe_response_budget(model.response_budget_field(&operation))
                .idempotency(operation.idempotency())
                .maybe_summary(summary)
                .build();
            registry.insert(registered);
        }
        Ok(registry)
    }

    fn insert(&mut self, operation: RegisteredOperation) {
        let index = self.operations.len();
        self.by_cli_name
            .insert(operation.cli_name().to_owned(), index);
        self.by_full_name.insert(operation.full_name(), index);
        self.by_path.insert(operation.path(), index);
        self.operations.push(operation);
    }

    /// Every operation, in the order of the descriptor set.
    #[must_use]
    pub fn operations(&self) -> &[RegisteredOperation] {
        &self.operations
    }

    /// Number of operations.
    #[must_use]
    pub fn len(&self) -> usize {
        self.operations.len()
    }

    /// Whether the contract has no operation.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.operations.is_empty()
    }

    /// The operation named `name` on the command line.
    #[must_use]
    pub fn by_cli_name(&self, name: &str) -> Option<&RegisteredOperation> {
        self.by_cli_name
            .get(name)
            .and_then(|index| self.operations.get(*index))
    }

    /// The operation with the full name `full_name`: service, a dot, method.
    #[must_use]
    pub fn by_full_name(&self, full_name: &str) -> Option<&RegisteredOperation> {
        self.by_full_name
            .get(full_name)
            .and_then(|index| self.operations.get(*index))
    }

    /// The operation served at `path` of a Connect request: a slash, the service, a slash, the method.
    #[must_use]
    pub fn by_path(&self, path: &str) -> Option<&RegisteredOperation> {
        self.by_path
            .get(path)
            .and_then(|index| self.operations.get(*index))
    }

    /// The operations whose effect class is `effect`.
    pub fn with_effect(
        &self,
        effect: EffectClass,
    ) -> impl Iterator<Item = &RegisteredOperation> + '_ {
        self.operations
            .iter()
            .filter(move |operation| operation.effect() == effect)
    }

    /// The operations exposed through MCP as `exposure`.
    pub fn with_mcp(
        &self,
        exposure: McpExposure,
    ) -> impl Iterator<Item = &RegisteredOperation> + '_ {
        self.operations
            .iter()
            .filter(move |operation| operation.mcp() == exposure)
    }
}
