use std::borrow::Cow;
use std::collections::BTreeMap;

use precision_api::constants::CANCELLED_CALL_MESSAGE;
use precision_api::{
    CallFailure, Cancellation, RawCall, TaskTransport, page_items_member, restate_refusals,
};
use precision_attribution::AttributionRecord;
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use rmcp::model::CallToolResult;
use serde_json::{Map, Value};

use super::call_outcome::CallOutcome;
use crate::catalog::CatalogTool;
use crate::constants::{
    CANCELED_CODE, ITEM_ID_MEMBER, OVER_BUDGET_REMEDY, PAGE_BUDGET_MEMBERS, PAGE_SIZE_MEMBERS,
    PAGE_TOKEN_MEMBERS, REFUSALS_MEMBER, RESOURCE_EXHAUSTED_CODE,
};
use crate::marking::MarkedAnswer;

/// One tool call, whose budget of bytes holds on the text the client receives, once marked.
///
/// The handlers bound what they answer; the marks a text needs add to it, and by a factor the text chooses.
/// A page that passes its budget once marked is asked again with fewer items, and an item that passes it alone is
/// refused by the handlers, which name it and give the token past it. Any other answer above its budget is
/// refused whole.
/// A call of a task that was cancelled before it changed anything has no result.
pub(super) struct BudgetedCall<'a> {
    pub(super) entry: &'a CatalogTool,
    pub(super) transport: &'a TaskTransport,
    pub(super) who: &'a AttributionRecord,
    pub(super) bounds: &'a ResourceBounds,
    /// The cancellation of the task the call runs as.
    pub(super) cancellation: Option<&'a Cancellation>,
}

/// The bytes the page of a refused item takes once marked, by item.
type Needed = BTreeMap<String, u64>;

/// Why the handlers gave no answer.
enum Unanswered {
    /// The call stopped for its cancellation, having changed nothing.
    Cancelled,
    /// The handlers or the transport refused it.
    Refused(CallFailure),
}

impl BudgetedCall<'_> {
    /// The result of the call with the arguments `body`.
    /// `None` when the call was cancelled before it changed anything.
    pub(super) async fn answer(&self, body: &str) -> Option<CallToolResult> {
        let marks = self.entry.marks();
        let answer = match self.send(body).await {
            Ok(answer) => answer,
            Err(unanswered) => return self.unanswered(unanswered),
        };
        let budget = self.budget(body);
        // Only a read may be asked again, for fewer items or for what a refused one takes.
        let listing = match page_items_member(self.entry.operation().response()) {
            Some(member) if self.entry.operation().is_read_only() => {
                match serde_json::from_str::<Value>(body) {
                    Ok(Value::Object(arguments)) => Some((member, arguments)),
                    _ => None,
                }
            }
            _ => None,
        };
        let mut needed = Needed::new();
        let answer = match &listing {
            Some((_, arguments)) => {
                match self.stated(arguments, budget, answer, &mut needed).await {
                    Ok(answer) => answer,
                    Err(unanswered) => return self.unanswered(unanswered),
                }
            }
            None => answer,
        };
        let marked = marks.mark(&answer);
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
                return Some(CallOutcome::recorded(marked, notice, budget));
            }
            return Some(CallOutcome::marked(marked));
        }
        // The first call of a listing already succeeded: a smaller page of it can be asked.
        if let Some((member, arguments)) = &listing {
            return self
                .fewer_items(arguments, &answer, member, budget, &mut needed)
                .await;
        }
        Some(Self::over_budget(marked.text().len(), budget))
    }

    /// The result of `answer`, marked, within the budget of the call of `body`.
    pub(super) fn give(&self, body: &str, answer: &str) -> CallToolResult {
        let marked = self.entry.marks().mark(answer);
        let budget = self.budget(body);
        if fits(&marked, budget) {
            CallOutcome::marked(marked)
        } else {
            Self::over_budget(marked.text().len(), budget)
        }
    }

    /// The path of the operation the call reaches.
    pub(super) fn path(&self) -> String {
        self.entry.operation().path()
    }

    /// Whether the task of the call was asked to cancel.
    fn asked_to_cancel(&self) -> bool {
        self.cancellation.is_some_and(Cancellation::requested)
    }

    /// The result of a call the handlers gave no answer to, `None` when it was cancelled.
    fn unanswered(&self, unanswered: Unanswered) -> Option<CallToolResult> {
        match unanswered {
            Unanswered::Cancelled => None,
            Unanswered::Refused(failure) => Some(CallOutcome::of(Err(failure), self.entry.marks())),
        }
    }

    /// The largest page of the listing of `arguments` that fits `budget`.
    /// `answer` is the page as asked and `member` the list of its items.
    async fn fewer_items(
        &self,
        arguments: &Map<String, Value>,
        answer: &str,
        member: &str,
        budget: u64,
        needed: &mut Needed,
    ) -> Option<CallToolResult> {
        let marks = self.entry.marks();
        let mut found = None;
        let (mut low, mut high) = (1, Outcomes::of(answer, member).all().saturating_sub(1));
        while low <= high {
            let size = low + (high - low) / 2;
            let page = match self.send(&page_of(arguments, size, None)).await {
                Ok(page) => page,
                Err(unanswered) => return self.unanswered(unanswered),
            };
            let page = match self.stated(arguments, budget, page, needed).await {
                Ok(page) => page,
                Err(unanswered) => return self.unanswered(unanswered),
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
            Some(marked) => Some(CallOutcome::marked(marked)),
            None => {
                self.without_first_item(arguments, member, budget, needed)
                    .await
            }
        }
    }

    /// The page past the first item, which alone passes `budget` once marked: the handlers are asked for it under
    /// a budget it cannot meet, so they refuse it by name and give the token past it.
    ///
    /// The figures of the refusal are those of this call: its budget, and the bytes the page of the item takes.
    async fn without_first_item(
        &self,
        arguments: &Map<String, Value>,
        member: &str,
        budget: u64,
        needed: &mut Needed,
    ) -> Option<CallToolResult> {
        let marks = self.entry.marks();
        let alone = match self.send(&page_of(arguments, 1, None)).await {
            Ok(alone) => alone,
            Err(unanswered) => return self.unanswered(unanswered),
        };
        let alone = match self.stated(arguments, budget, alone, needed).await {
            Ok(alone) => alone,
            Err(unanswered) => return self.unanswered(unanswered),
        };
        let marked = marks.mark(&alone);
        if fits(&marked, budget) {
            return Some(CallOutcome::marked(marked));
        }
        let item_bytes = length(&marked);
        let mut cap = u64::try_from(alone.len()).unwrap_or(u64::MAX).min(budget);
        loop {
            cap = cap.saturating_sub(1);
            let page = match self.send(&page_of(arguments, 1, Some(cap))).await {
                Ok(page) => page,
                Err(unanswered) => return self.unanswered(unanswered),
            };
            if Outcomes::of(&page, member).listed == 0 {
                let stated =
                    restate_refusals(&page, |_| Some((budget, item_bytes))).unwrap_or(page);
                let refused = marks.mark(&stated);
                if fits(&refused, budget) {
                    return Some(CallOutcome::marked(refused));
                }
            }
            if cap == 0 {
                return Some(Self::over_budget(marked.text().len(), budget));
            }
            cap /= 2;
        }
    }

    /// `page` with each refusal stating the figures of this call: its `budget`, and the item's marked bytes.
    ///
    /// The handlers refuse an item whose own bytes pass the budget, and state those, fewer than it takes here.
    async fn stated(
        &self,
        arguments: &Map<String, Value>,
        budget: u64,
        page: String,
        needed: &mut Needed,
    ) -> Result<String, Unanswered> {
        let refused = refused_items(&page);
        if refused.is_empty() {
            return Ok(page);
        }
        for item in &refused {
            if !needed.contains_key(item)
                && let Some(bytes) = self.item_bytes(arguments, item).await?
            {
                needed.insert(item.clone(), bytes);
            }
        }
        let restated =
            restate_refusals(&page, |item| needed.get(item).map(|&bytes| (budget, bytes)));
        Ok(restated.unwrap_or(page))
    }

    /// The bytes the page of the refused item `item` takes once marked, alone on it.
    ///
    /// `None` when no page of the listing gets to it, or when it passes `api-response-size` before any mark:
    /// the figures of the handlers then stand.
    async fn item_bytes(
        &self,
        arguments: &Map<String, Value>,
        item: &str,
    ) -> Result<Option<u64>, Unanswered> {
        // The shortest page from the start of this one that refuses the item ends on it.
        let mut before = None;
        let (mut low, mut high) = (1_usize, self.page_entries());
        while low < high {
            let size = low + (high - low) / 2;
            let page = self.send(&page_of(arguments, size, None)).await?;
            if refused_items(&page).iter().any(|refused| refused == item) {
                high = size;
            } else {
                low = size + 1;
                before = Some(page);
            }
        }
        let mut arguments = arguments.clone();
        if low > 1 {
            // The page that stops short of the item gives the token the item follows.
            if before.is_none() {
                before = Some(self.send(&page_of(&arguments, low - 1, None)).await?);
            }
            let Some(token) = before.as_deref().and_then(RawCall::next_page_token) else {
                return Ok(None);
            };
            set(&mut arguments, PAGE_TOKEN_MEMBERS, Value::from(token));
        }
        let most = self.bounds.limit(ResourceBound::ApiResponseSize);
        let alone = self.send(&page_of(&arguments, 1, Some(most))).await?;
        if !refused_items(&alone).is_empty() {
            return Ok(None);
        }
        Ok(Some(length(&self.entry.marks().mark(&alone))))
    }

    /// The most items a page holds under the bounds of the call.
    fn page_entries(&self) -> usize {
        usize::try_from(self.bounds.limit(ResourceBound::PageEntries)).unwrap_or(usize::MAX)
    }

    /// The answer of the handlers to `body`.
    /// A call whose task was asked to cancel is not sent.
    async fn send(&self, body: &str) -> Result<String, Unanswered> {
        if self.asked_to_cancel() {
            return Err(Unanswered::Cancelled);
        }
        let operation = self.entry.operation();
        let body = match operation.response_budget() {
            Some(field) => Cow::Owned(
                RawCall::with_response_budget(body, field, self.bounds)
                    .map_err(Unanswered::Refused)?,
            ),
            None => Cow::Borrowed(body),
        };
        let path = operation.path();
        let answer = if operation.paged() {
            RawCall::send_paged(self.transport, self.who, &path, &body, self.bounds).await
        } else {
            RawCall::send_bounded(self.transport, self.who, &path, &body, self.bounds).await
        };
        answer.map_err(|failure| {
            let stopped = failure.code() == CANCELED_CODE
                && failure
                    .account()
                    .is_some_and(|account| account == CANCELLED_CALL_MESSAGE);
            if stopped {
                Unanswered::Cancelled
            } else {
                Unanswered::Refused(failure)
            }
        })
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
    length(marked) <= budget
}

/// The bytes of the text of `marked`.
fn length(marked: &MarkedAnswer) -> u64 {
    u64::try_from(marked.text().len()).unwrap_or(u64::MAX)
}

/// The identities of the items `page` refuses, in their order.
fn refused_items(page: &str) -> Vec<String> {
    let Ok(Value::Object(members)) = serde_json::from_str::<Value>(page) else {
        return Vec::new();
    };
    members
        .get(REFUSALS_MEMBER)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|refusal| refusal.get(ITEM_ID_MEMBER)?.as_str().map(str::to_owned))
        .collect()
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

/// What a page of a listing holds for the items it was asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Outcomes {
    /// The items the page lists.
    listed: usize,
    /// The items the page refuses by name.
    refused: usize,
}

impl Outcomes {
    /// The outcomes of `page`, whose items are in its list `member`.
    fn of(page: &str, member: &str) -> Self {
        let Ok(Value::Object(members)) = serde_json::from_str::<Value>(page) else {
            return Self::default();
        };
        let length = |name: &str| {
            members
                .get(name)
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        };
        Self {
            listed: length(member),
            refused: length(REFUSALS_MEMBER),
        }
    }

    /// The items the page stands for, the refused ones included.
    const fn all(self) -> usize {
        self.listed.saturating_add(self.refused)
    }
}

#[cfg(test)]
mod tests {
    use precision_api::page_item_members;
    use precision_contract_projection::{DescriptorModel, SchemaProjector};
    use serde_json::{Map, Value, json};

    use super::Outcomes;

    #[test]
    fn the_items_of_each_paged_response_are_counted_in_their_own_list() {
        let model = DescriptorModel::from_bytes(precision_contract::DESCRIPTOR_SET).unwrap();
        let projector = SchemaProjector::new(&model);
        assert_eq!(page_item_members().len(), 12);
        for &(response, member) in page_item_members() {
            let schema = projector.message_schema(response).unwrap();
            // Every other list of the response is longer than its items and its refusals together.
            let mut page: Map<String, Value> = schema["properties"]
                .as_object()
                .unwrap()
                .iter()
                .filter(|(_, property)| property["type"] == json!("array"))
                .map(|(name, _)| (name.clone(), json!([1, 2, 3, 4, 5, 6, 7])))
                .collect();
            assert!(page.contains_key(member), "{response}: {member}");
            assert!(page.contains_key("refusals"), "{response}");
            page.insert(member.to_owned(), json!([1, 2, 3]));
            page.insert("refusals".to_owned(), json!([1, 2]));

            let counted = Outcomes::of(&Value::Object(page).to_string(), member);

            assert_eq!(
                counted,
                Outcomes {
                    listed: 3,
                    refused: 2
                },
                "{response}"
            );
            assert_eq!(counted.all(), 5, "{response}");
        }
    }
}
