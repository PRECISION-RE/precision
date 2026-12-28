use std::time::Duration;

use serde_json::Value;

use super::{McpSession, text_of};

/// The longest a test waits for one page of a tool.
const PAGE_BOUND: Duration = Duration::from_secs(120);

/// The text of every page the tool `name` answers for `arguments`, following its page tokens.
pub(crate) async fn tool_pages(
    session: &McpSession,
    name: &'static str,
    arguments: &Value,
) -> Vec<String> {
    let mut pages = Vec::new();
    let mut arguments = arguments.clone();
    loop {
        let result = tokio::time::timeout(PAGE_BOUND, session.call(name, arguments.clone()))
            .await
            .unwrap_or_else(|elapsed| panic!("page {} of {name}: {elapsed}", pages.len() + 1));
        assert_eq!(result.is_error, Some(false), "{result:?}");
        let text = text_of(&result);
        let page: Value = serde_json::from_str(&text).unwrap();
        pages.push(text);
        match page["nextPageToken"].as_str() {
            Some(token) if !token.is_empty() => arguments["pageToken"] = token.into(),
            _ => return pages,
        }
    }
}
