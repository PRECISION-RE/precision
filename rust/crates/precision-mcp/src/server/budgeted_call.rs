use std::borrow::Cow;

use precision_api::{CallFailure, RawCall};
use precision_attribution::AttributionRecord;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use precision_transport::LocalTransport;
use rmcp::model::CallToolResult;
use serde_json::{Map, Value};

use super::call_outcome::CallOutcome;
use crate::catalog::CatalogTool;
use crate::constants::{
    OVER_BUDGET_REMEDY, PAGE_BUDGET_MEMBERS, PAGE_SIZE_MEMBERS, REFUSALS_MEMBER,
    RESOURCE_EXHAUSTED_CODE,
};
use crate::marking::MarkedAnswer;

/// One tool call, whose budget of bytes holds on the text the client receives, once marked.
///
/// The handlers bound what they answer; the marks a text needs add to it, and by a factor the text chooses.
/// A page that passes its budget once marked is asked again with fewer items, and an item that passes it alone is
/// refused by the handlers, which name it and give the token past it. Any other answer above its budget is
/// refused whole.
pub(super) struct BudgetedCall<'a> {
    pub(super) entry: &'a CatalogTool,
    pub(super) transport: &'a LocalTransport,
    pub(super) who: &'a AttributionRecord,
    pub(super) bounds: &'a ResourceBounds,
}

impl BudgetedCall<'_> {
    /// The result of the call with the arguments `body`.
    pub(super) async fn answer(&self, body: &str) -> CallToolResult {
        let marks = self.entry.marks();
        let answer = match self.send(body).await {
            Ok(answer) => answer,
            Err(failure) => return CallOutcome::of(Err(failure), marks),
        };
        let marked = marks.mark(&answer);
        let budget = self.budget(body);
        if fits(&marked, budget) {
            if !self.entry.operation().is_read_only()
                && let Some(notice) = RawCall::decision_notice(
                    self.transport,
                    self.who,
                    &self.entry.operation().path(),
                    body,
                    &answer,
                    self.bounds,
                )
                .await
            {
                return CallOutcome::recorded(marked, notice, budget);
            }
            return CallOutcome::marked(marked);
        }
        // Only a read may be repeated to fit a smaller page. The first call already succeeded.
        if self.entry.operation().paged()
            && self.entry.operation().is_read_only()
            && let Ok(Value::Object(arguments)) = serde_json::from_str::<Value>(body)
        {
            return self.fewer_items(&arguments, &answer, budget).await;
        }
        Self::over_budget(marked.text().len(), budget)
    }

    /// The largest page of the listing of `arguments` that fits `budget`, `answer` being the page as asked.
    async fn fewer_items(
        &self,
        arguments: &Map<String, Value>,
        answer: &str,
        budget: u64,
    ) -> CallToolResult {
        let marks = self.entry.marks();
        let mut found = None;
        let (mut low, mut high) = (1, items(answer).saturating_sub(1));
        while low <= high {
            let size = low + (high - low) / 2;
            let page = match self.send(&page_of(arguments, size, None)).await {
                Ok(page) => page,
                Err(failure) => return CallOutcome::of(Err(failure), marks),
            };
            let marked = marks.mark(&page);
            if fits(&marked, budget) {
                found = Some(marked);
                low = size + 1;
            } else {
                high = size - 1;
            }
        }
        match found {
            Some(marked) => CallOutcome::marked(marked),
            None => self.without_first_item(arguments, budget).await,
        }
    }

    /// The page past the first item, which alone passes `budget` once marked: the handlers are asked for it under
    /// a budget it cannot meet, so they refuse it by name and give the token past it.
    async fn without_first_item(
        &self,
        arguments: &Map<String, Value>,
        budget: u64,
    ) -> CallToolResult {
        let marks = self.entry.marks();
        let alone = match self.send(&page_of(arguments, 1, None)).await {
            Ok(alone) => alone,
            Err(failure) => return CallOutcome::of(Err(failure), marks),
        };
        let marked = marks.mark(&alone);
        if fits(&marked, budget) {
            return CallOutcome::marked(marked);
        }
        let mut cap = u64::try_from(alone.len()).unwrap_or(u64::MAX).min(budget);
        loop {
            cap = cap.saturating_sub(1);
            let page = match self.send(&page_of(arguments, 1, Some(cap))).await {
                Ok(page) => page,
                Err(failure) => return CallOutcome::of(Err(failure), marks),
            };
            let refused = marks.mark(&page);
            if items_kept(&page) == 0 && fits(&refused, budget) {
                return CallOutcome::marked(refused);
            }
            if cap == 0 {
                return Self::over_budget(marked.text().len(), budget);
            }
            cap /= 2;
        }
    }

    /// The answer of the handlers to `body`.
    async fn send(&self, body: &str) -> Result<String, CallFailure> {
        let operation = self.entry.operation();
        let body = match operation.response_budget() {
            Some(field) => Cow::Owned(RawCall::with_response_budget(body, field, self.bounds)?),
            None => Cow::Borrowed(body),
        };
        let path = operation.path();
        if operation.paged() {
            RawCall::send_paged(self.transport, self.who, &path, &body, self.bounds).await
        } else {
            RawCall::send_bounded(self.transport, self.who, &path, &body, self.bounds).await
        }
    }

    /// The bytes the text of the result of `body` may take: what the call offers, within `api-response-size`.
    fn budget(&self, body: &str) -> u64 {
        let configured = self.bounds.limit(ResourceBound::ApiResponseSize);
        let operation = self.entry.operation();
        let offered = if operation.paged() {
            RawCall::offered_page_bytes(body)
        } else {
            operation.response_budget().and_then(|field| {
                field
                    .with_offer(body, configured)
                    .ok()
                    .and_then(|offer| offer.offered_bytes())
            })
        };
        offered.map_or(configured, |offered| offered.min(configured))
    }

    /// The refusal of an answer of `length` bytes once marked, above its `budget`.
    fn over_budget(length: usize, budget: u64) -> CallToolResult {
        CallOutcome::refused(
            RESOURCE_EXHAUSTED_CODE,
            &format!(
                "the operation completed. Its answer takes {length} bytes once its texts are marked, more than the {budget} bytes of {}",
                ResourceBound::ApiResponseSize.name()
            ),
            OVER_BUDGET_REMEDY,
        )
    }
}

fn fits(marked: &MarkedAnswer, budget: u64) -> bool {
    u64::try_from(marked.text().len()).is_ok_and(|length| length <= budget)
}

/// The arguments `arguments` asking for a page of `size` items, within `budget` bytes when stated.
fn page_of(arguments: &Map<String, Value>, size: usize, budget: Option<u64>) -> String {
    let mut arguments = arguments.clone();
    set(&mut arguments, PAGE_SIZE_MEMBERS, Value::from(size));
    if let Some(budget) = budget {
        set(&mut arguments, PAGE_BUDGET_MEMBERS, Value::from(budget));
    }
    Value::Object(arguments).to_string()
}

/// Sets a request field under its first spelling, the others removed.
fn set(arguments: &mut Map<String, Value>, spellings: [&str; 2], value: Value) {
    let [json_name, proto_name] = spellings;
    arguments.remove(proto_name);
    arguments.insert(json_name.to_owned(), value);
}

/// The items a page holds, the refused ones apart.
fn items_kept(page: &str) -> usize {
    listed(page, false)
}

/// The items a page stands for, the refused ones included.
fn items(page: &str) -> usize {
    listed(page, true)
}

/// The length of the longest list of a page that is not its refusals, plus the refusals when `refused`.
fn listed(page: &str, refused: bool) -> usize {
    let Ok(Value::Object(members)) = serde_json::from_str::<Value>(page) else {
        return 0;
    };
    let mut kept = 0;
    let mut refusals = 0;
    for (name, member) in &members {
        let Some(list) = member.as_array() else {
            continue;
        };
        if name == REFUSALS_MEMBER {
            refusals = list.len();
        } else {
            kept = kept.max(list.len());
        }
    }
    if refused {
        kept.saturating_add(refusals)
    } else {
        kept
    }
}
