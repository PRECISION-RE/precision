use std::collections::BTreeMap;

use precision_api::CallFailure;
use precision_api::constants::CANCELLED_CALL_MESSAGE;
use precision_contract_projection::TextOrigin;
use rmcp::model::{CallToolResult, ContentBlock, JsonObject, MetaObject};
use serde_json::Value;

use crate::constants::{CANCELED_CODE, DECISION_NOTICE_META_KEY, TEXT_ORIGIN_META_KEY};
use crate::marking::{MarkedAnswer, TextMarks, member};

/// What a tool call gives the client, from the answer of the operation.
///
/// The text content is the answer as the handlers wrote it, byte for byte, but for each value the product did not
/// write, which stands inside its mark; the structured content is the same document parsed, and `_meta` counts
/// the marks. A failure of the operation is a result the model can read and act on, not a protocol error: its code,
/// its message marked, and the remedy the product names, plain.
#[derive(Debug, Clone, Copy)]
pub struct CallOutcome;

impl CallOutcome {
    /// The result of the call that answered `answer`, its texts marked as `marks` says.
    #[must_use]
    pub fn of(answer: Result<String, CallFailure>, marks: &TextMarks) -> CallToolResult {
        match answer {
            Ok(text) => Self::marked(marks.mark(&text)),
            Err(failure) => {
                let message = failure.account();
                Self::error(TextMarks::refusal(
                    failure.code(),
                    message.as_deref(),
                    failure.remedy(),
                ))
            }
        }
    }

    /// The result of a call that stopped for its cancellation and has no task to say so.
    pub(super) fn cancelled() -> CallToolResult {
        Self::error(TextMarks::refusal(
            CANCELED_CODE,
            Some(CANCELLED_CALL_MESSAGE),
            None,
        ))
    }

    /// The result of the answer `marked`.
    pub(super) fn marked(marked: MarkedAnswer) -> CallToolResult {
        let meta = Self::meta(marked.counts());
        let text = marked.into_text();
        let structured = serde_json::from_str::<Value>(&text).ok();
        let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
        result.structured_content = structured;
        result.meta = meta;
        result
    }

    /// Preserve the successful receipt as the first block and as structured content.
    /// The fixed notice is always in metadata. Its visible copy shares the text budget.
    pub(super) fn recorded(
        marked: MarkedAnswer,
        notice: &'static str,
        budget: u64,
    ) -> CallToolResult {
        let fits = marked
            .text()
            .len()
            .checked_add(notice.len())
            .is_some_and(|length| length as u64 <= budget);
        let mut result = Self::marked(marked);
        let meta = result
            .meta
            .get_or_insert_with(|| MetaObject(JsonObject::new()));
        meta.0
            .insert(DECISION_NOTICE_META_KEY.to_owned(), Value::from(notice));
        if fits {
            result.content.push(ContentBlock::text(notice));
        }
        result
    }

    /// The result of a call the server refuses with `code`, `message` and the `remedy` it names.
    pub(super) fn refused(code: &str, message: &str, remedy: &'static str) -> CallToolResult {
        Self::error(TextMarks::refusal(code, Some(message), Some(remedy)))
    }

    fn error(refusal: MarkedAnswer) -> CallToolResult {
        let meta = Self::meta(refusal.counts());
        let mut result = CallToolResult::error(vec![ContentBlock::text(refusal.into_text())]);
        result.meta = meta;
        result
    }

    /// The `_meta` of a result that marks a text: the count of its marks by member.
    fn meta(counts: &BTreeMap<TextOrigin, u64>) -> Option<MetaObject> {
        let counted: JsonObject = counts
            .iter()
            .filter_map(|(&origin, &count)| {
                member(origin).map(|name| (name.to_owned(), Value::from(count)))
            })
            .collect();
        (!counted.is_empty()).then(|| {
            MetaObject(
                std::iter::once((TEXT_ORIGIN_META_KEY.to_owned(), Value::Object(counted)))
                    .collect(),
            )
        })
    }
}
