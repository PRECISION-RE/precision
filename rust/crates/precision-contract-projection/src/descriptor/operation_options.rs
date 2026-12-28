use super::effect_class::EffectClass;
use super::mcp_exposure::McpExposure;

/// The registry metadata of an operation, read from the `operation` option of its method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationOptions {
    effect: EffectClass,
    cli_name: String,
    mcp: McpExposure,
    long_running: bool,
}

#[bon::bon]
impl OperationOptions {
    /// Options with the given values.
    #[must_use]
    #[builder]
    pub fn new(
        effect: EffectClass,
        cli_name: String,
        mcp: McpExposure,
        long_running: bool,
    ) -> Self {
        Self {
            effect,
            cli_name,
            mcp,
            long_running,
        }
    }

    /// What the operation does to the project.
    #[must_use]
    pub const fn effect(&self) -> EffectClass {
        self.effect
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
}
