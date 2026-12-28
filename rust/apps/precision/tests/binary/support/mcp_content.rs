use rmcp::model::CallToolResult;
use serde_json::Value;

pub(crate) fn text_of(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|block| block.as_text().map(|text| text.text.clone()))
        .collect()
}

/// `value`, an answer of a tool, with each mark replaced by the text it holds, which is the answer of the other
/// surfaces for a program whose texts a reader sees whole.
pub(crate) fn unmarked(value: Value) -> Value {
    match value {
        Value::Object(members) if members.len() == 1 => match members.into_iter().next() {
            Some((name, Value::String(text)))
                if matches!(name.as_str(), "programText" | "recordedText" | "mixedText") =>
            {
                Value::String(text)
            }
            Some((name, member)) => {
                Value::Object(std::iter::once((name, unmarked(member))).collect())
            }
            None => Value::Object(serde_json::Map::new()),
        },
        Value::Object(members) => Value::Object(
            members
                .into_iter()
                .map(|(name, member)| (name, unmarked(member)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(unmarked).collect()),
        other => other,
    }
}
