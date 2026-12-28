use std::sync::Arc;

use precision_registry::RegisteredOperation;
use rmcp::model::Tool;

use crate::marking::TextMarks;

/// A tool of the server with the operation it calls.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogTool {
    tool: Tool,
    operation: RegisteredOperation,
    marks: Arc<TextMarks>,
}

#[bon::bon]
impl CatalogTool {
    /// The listed tool, the registered operation it calls and the marks of its answers.
    #[must_use]
    #[builder(finish_fn = build)]
    pub(super) const fn new(
        tool: Tool,
        operation: RegisteredOperation,
        marks: Arc<TextMarks>,
    ) -> Self {
        Self {
            tool,
            operation,
            marks,
        }
    }

    /// The tool as the client lists it.
    #[must_use]
    pub const fn tool(&self) -> &Tool {
        &self.tool
    }

    /// The operation the tool calls.
    #[must_use]
    pub const fn operation(&self) -> &RegisteredOperation {
        &self.operation
    }

    /// The marks of the texts of the answers of the tool.
    #[must_use]
    pub const fn marks(&self) -> &Arc<TextMarks> {
        &self.marks
    }
}
