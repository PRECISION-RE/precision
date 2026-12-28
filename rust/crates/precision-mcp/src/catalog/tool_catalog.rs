use std::sync::Arc;

use precision_contract_projection::{DescriptorModel, McpExposure, SchemaProjector};
use precision_registry::{OperationRegistry, RegisteredOperation};
use rmcp::model::{JsonObject, MetaObject, Tool};
use serde_json::Value;

use super::catalog_tool::CatalogTool;
use super::effect_annotations::EffectAnnotations;
use crate::constants::TEXT_ORIGIN_META_KEY;
use crate::error::McpSetupError;
use crate::marking::{TextMarks, member};

/// The tools of the server, generated from the operation registry.
///
/// One tool per operation the registry exposes as a tool. The name of a tool is the command line name of its
/// operation, unchanged: MCP allows letters, digits, underscore, hyphen and dot in a tool name, and the registry
/// names are lowercase words joined by hyphens, so a model and an operator call an operation by the same name. The
/// input and the output schema are the JSON Schema of the request and of the response, the documents the command
/// line model carries, but for the objects that mark the texts of an answer the product did not write.
#[derive(Debug, Clone)]
pub struct ToolCatalog {
    entries: Vec<CatalogTool>,
}

#[bon::bon]
impl ToolCatalog {
    /// The tools of the operations of `registry` that are exposed as tools, in registry order.
    ///
    /// # Errors
    ///
    /// [`McpSetupError`] when the schema of a message cannot be built or is not an object.
    #[builder]
    pub fn new(
        registry: &OperationRegistry,
        model: &DescriptorModel,
    ) -> Result<Self, McpSetupError> {
        let projector = SchemaProjector::new(model);
        let entries = registry
            .with_mcp(McpExposure::Tool)
            .map(|operation| Self::entry(projector, operation))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { entries })
    }

    fn entry(
        projector: SchemaProjector<'_>,
        operation: &RegisteredOperation,
    ) -> Result<CatalogTool, McpSetupError> {
        let schema = |message: &str, which: &'static str| {
            let value =
                projector
                    .message_schema(message)
                    .map_err(|source| McpSetupError::Schema {
                        operation: operation.full_name(),
                        source,
                    })?;
            match value {
                Value::Object(object) => Ok(Arc::new(object)),
                _ => Err(McpSetupError::SchemaNotAnObject {
                    operation: operation.full_name(),
                    which,
                }),
            }
        };
        let input: Arc<JsonObject> = schema(operation.request(), "input")?;
        let marks = Arc::new(TextMarks::of(Value::Object(Arc::unwrap_or_clone(schema(
            operation.response(),
            "output",
        )?))));
        let Value::Object(output) = marks.published() else {
            return Err(McpSetupError::SchemaNotAnObject {
                operation: operation.full_name(),
                which: "output",
            });
        };
        let summary = operation
            .summary()
            .unwrap_or_else(|| operation.cli_name())
            .to_owned();
        let description = if operation.caches_report() {
            format!(
                "{summary} This operation can store a reusable analysis report in the project cache. It may also finish writing files for changes already recorded in the journal. It adds no journal entry."
            )
        } else {
            summary.clone()
        };
        let mut tool = Tool::new(operation.cli_name().to_owned(), description, input)
            .with_title(summary)
            .with_raw_output_schema(Arc::new(output))
            .with_annotations(EffectAnnotations::of(operation));
        tool.meta = Self::origin_meta(&marks);
        Ok(CatalogTool::builder()
            .tool(tool)
            .operation(operation.clone())
            .marks(marks)
            .build())
    }

    /// The `_meta` of a tool whose answers can mark a text: the members they can carry.
    fn origin_meta(marks: &TextMarks) -> Option<MetaObject> {
        let members: Vec<Value> = marks
            .origins()
            .into_iter()
            .filter_map(member)
            .map(Value::from)
            .collect();
        (!members.is_empty()).then(|| {
            MetaObject(
                std::iter::once((TEXT_ORIGIN_META_KEY.to_owned(), Value::Array(members))).collect(),
            )
        })
    }

    /// The tools with the operations they call.
    #[must_use]
    pub fn entries(&self) -> &[CatalogTool] {
        &self.entries
    }

    /// The tool named `name`.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&CatalogTool> {
        self.entries.iter().find(|entry| entry.tool().name == name)
    }

    /// The tools as a client lists them.
    #[must_use]
    pub fn tools(&self) -> Vec<Tool> {
        self.entries
            .iter()
            .map(|entry| entry.tool().clone())
            .collect()
    }
}
