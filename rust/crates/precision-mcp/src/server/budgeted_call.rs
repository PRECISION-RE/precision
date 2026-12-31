use std::borrow::Cow;

use precision_api::{CallFailure, RawCall, page_items_member};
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
        if self.entry.operation().is_read_only()
            && let Some(member) = page_items_member(self.entry.operation().response())
            && let Ok(Value::Object(arguments)) = serde_json::from_str::<Value>(body)
        {
            return self.fewer_items(&arguments, &answer, member, budget).await;
        }
        Self::over_budget(marked.text().len(), budget)
    }

    /// The largest page of the listing of `arguments` that fits `budget`.
    /// `answer` is the page as asked and `member` the list of its items.
    async fn fewer_items(
        &self,
        arguments: &Map<String, Value>,
        answer: &str,
        member: &str,
        budget: u64,
    ) -> CallToolResult {
        let marks = self.entry.marks();
        let mut found = None;
        let (mut low, mut high) = (1, Outcomes::of(answer, member).all().saturating_sub(1));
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
            None => self.without_first_item(arguments, member, budget).await,
        }
    }

    /// The page past the first item, which alone passes `budget` once marked: the handlers are asked for it under
    /// a budget it cannot meet, so they refuse it by name and give the token past it.
    async fn without_first_item(
        &self,
        arguments: &Map<String, Value>,
        member: &str,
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
            if Outcomes::of(&page, member).listed == 0 && fits(&refused, budget) {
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
