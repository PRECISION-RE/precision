//! The byte budget a client gives holds on the text it receives, marks and escapes included.

use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, referenced_wide_strings_image};
use rmcp::model::CallToolResult;
use serde_json::{Value, json};

use crate::support::{Harness, LOAD_PATH, text_of};

/// Two characters that are not seen, in turn, so that no run shortens what writes them.
const HIDDEN: &str = "\u{ad}\u{200b}";

/// A budget that a page of the hidden item passes once marked and not before, and that a page of a plain one fits.
/// A page with a token can be longer than a page of two short items, so no page is measured to set it.
const ONE_ITEM_BUDGET: usize = 2_500;

/// A program that refers to each of `texts`, held as UTF-16 strings of its data.
async fn analysed(harness: &Harness, texts: &[String]) -> String {
    let path = harness.directory.root().join("budgeted.exe");
    std::fs::write(&path, referenced_wide_strings_image(texts)).unwrap();
    let loaded = harness
        .direct(LOAD_PATH, &json!({ "path": path.to_str().unwrap() }))
        .await;
    let input = serde_json::from_str::<Value>(&loaded).unwrap()["input"]
        .as_str()
        .unwrap()
        .to_owned();
    let analysis = harness
        .call("analyze-static", json!({ "input": input }))
        .await;
    assert_eq!(analysis.is_error, Some(false), "{analysis:?}");
    input
}

fn answer(result: &CallToolResult) -> Value {
    assert_eq!(result.is_error, Some(false), "{result:?}");
    result.structured_content.clone().unwrap()
}

fn listed<'a>(page: &'a Value, member: &str) -> &'a [Value] {
    page.get(member)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

#[tokio::test]
async fn a_page_that_passes_its_budget_once_marked_holds_fewer_items_and_keeps_its_token() {
    let harness = Harness::attested().await;
    let texts: Vec<String> = ["first words", "second words", "third words"]
        .into_iter()
        .map(|words| format!("{words}{}", HIDDEN.repeat(12)))
        .collect();
    let input = analysed(&harness, &texts).await;
    let whole = harness
        .call("search-strings", json!({ "input": input }))
        .await;
    assert_eq!(listed(&answer(&whole), "strings").len(), 3);
    let budget = text_of(&whole).len() - 1;

    let mut found = Vec::new();
    let mut token = String::new();
    loop {
        let arguments =
            json!({ "input": input, "maxPageBytes": budget.to_string(), "pageToken": token });
        let result = harness.call("search-strings", arguments).await;
        let page = answer(&result);
        assert!(
            text_of(&result).len() <= budget,
            "{}",
            text_of(&result).len()
        );
        found.extend(listed(&page, "strings").iter().cloned());
        assert!(listed(&page, "refusals").is_empty(), "{page}");
        match page.get("nextPageToken").and_then(Value::as_str) {
            Some(next) => token = next.to_owned(),
            None => break,
        }
        assert!(found.len() < 3, "a later page holds what is left: {page}");
    }

    assert_eq!(found.len(), 3);
}

#[tokio::test]
async fn an_item_that_alone_passes_the_budget_once_marked_is_refused_by_name_and_the_listing_goes_on()
 {
    let harness = Harness::attested().await;
    let texts = [
        format!("hidden words{}", HIDDEN.repeat(100)),
        "plain words".to_owned(),
    ];
    let input = analysed(&harness, &texts).await;
    let alone = harness
        .call("search-strings", json!({ "input": input, "pageSize": 1 }))
        .await;
    assert!(text_of(&alone).len() > ONE_ITEM_BUDGET);
    let as_stored = answer(&alone)["strings"][0]["text"]["programText"]
        .as_str()
        .unwrap()
        .replace("\u{27e8}U+00AD\u{27e9}", "\u{ad}")
        .replace("\u{27e8}U+200B\u{27e9}", "\u{200b}");
    assert!(
        as_stored.len() < ONE_ITEM_BUDGET / 2,
        "only the marks pass the budget"
    );
    let budget = ONE_ITEM_BUDGET;

    let refused = harness
        .call(
            "search-strings",
            json!({ "input": input, "maxPageBytes": budget.to_string() }),
        )
        .await;

    let page = answer(&refused);
    assert!(text_of(&refused).len() <= budget);
    assert!(listed(&page, "strings").is_empty(), "{page}");
    assert_eq!(listed(&page, "refusals").len(), 1, "{page}");
    // The figures of the refusal are those of the call.
    let refusal = &page["refusals"][0];
    assert_eq!(refusal["limit"], json!(budget.to_string()), "{refusal}");
    let attempted: usize = refusal["attempted"].as_str().unwrap().parse().unwrap();
    assert!(attempted > budget, "{refusal}");
    let token = page["nextPageToken"].as_str().unwrap();
    let rest = harness
        .call(
            "search-strings",
            json!({ "input": input, "maxPageBytes": budget.to_string(), "pageToken": token }),
        )
        .await;
    let page = answer(&rest);
    assert_eq!(listed(&page, "strings").len(), 1, "{page}");
    assert_eq!(
        page["strings"][0]["text"],
        json!({ "programText": "plain words" })
    );
}

#[tokio::test]
async fn an_answer_without_pages_above_its_budget_once_marked_is_refused_with_its_length() {
    let harness = Harness::attested().await;
    let texts = [format!("hidden words{}", HIDDEN.repeat(100))];
    let path = harness.directory.root().join("unpaged.exe");
    std::fs::write(&path, referenced_wide_strings_image(&texts)).unwrap();
    let loaded = harness
        .direct(LOAD_PATH, &json!({ "path": path.to_str().unwrap() }))
        .await;
    let input = serde_json::from_str::<Value>(&loaded).unwrap()["input"]
        .as_str()
        .unwrap()
        .to_owned();
    let whole = harness
        .call("analyze-static", json!({ "input": input }))
        .await;
    assert_eq!(whole.is_error, Some(false), "{whole:?}");
    let marked = text_of(&whole).len();
    let bounds = precision_resource_bounds::ResourceBounds::builder()
        .api_response_size_bytes(u64::try_from(marked).unwrap() - 1)
        .build();
    let tight = Harness::attested_with_bounds(bounds).await;
    let loaded = tight
        .direct(LOAD_PATH, &json!({ "path": path.to_str().unwrap() }))
        .await;
    assert!(loaded.contains(&input));

    let result = tight
        .call("analyze-static", json!({ "input": input }))
        .await;

    assert_eq!(result.is_error, Some(true), "{result:?}");
    let refusal: Value = serde_json::from_str(&text_of(&result)).unwrap();
    assert_eq!(refusal["code"], json!("resource_exhausted"));
    let message = refusal["message"]["mixedText"].as_str().unwrap();
    assert!(message.contains("once its texts are marked"), "{message}");
    assert!(message.contains("operation completed"), "{message}");
    assert!(
        refusal["remedy"]
            .as_str()
            .unwrap()
            .contains("before repeating a change")
    );
    // The same MCP client can use the completed analysis without asking for the large string again.
    let functions = tight
        .call("list-functions", json!({ "input": input }))
        .await;
    let page = answer(&functions);
    assert_eq!(listed(&page, "functions").len(), 1, "{page}");
    // The API can read the original text without the expansion of its visible escapes.
    let stored = tight
        .direct(
            "/precision.query.v1.QueryService/SearchStrings",
            &json!({ "input": input }),
        )
        .await;
    let found: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(listed(&found, "strings").len(), 1, "{found}");
    assert_eq!(found["strings"][0]["text"], texts[0]);
    assert!(
        refusal["remedy"]
            .as_str()
            .unwrap()
            .contains("api-response-size"),
        "{refusal}"
    );
}

/// Budgets an agent gives a listing whose context it protects: one the line passes only once marked,
/// and one it passes before any mark.
const LISTING_BUDGETS: [usize; 2] = [30_000, 15_000];

/// A function listing holds a second list, the functions holding the address, on every page.
#[tokio::test]
async fn a_function_listing_goes_on_past_a_line_its_marked_text_makes_too_long() {
    for budget in LISTING_BUDGETS {
        a_long_line_is_refused_with_the_figures_of_the_call(budget).await;
    }
}

async fn a_long_line_is_refused_with_the_figures_of_the_call(listing_budget: usize) {
    let harness = Harness::attested().await;
    let texts = [format!("some words{}", HIDDEN.repeat(4_000))];
    let input = analysed(&harness, &texts).await;
    let address = json!({
        "stage": "IMAGE_STAGE_RUNTIME_IMAGE",
        "address": SMALL_IMAGE_TEXT_ADDRESS.to_string(),
    });
    let ask = |budget: usize, token: &str| {
        json!({
            "input": input,
            "address": address,
            "maxPageBytes": budget.to_string(),
            "pageToken": token,
        })
    };
    let mut lines = Vec::new();
    let mut refusals = Vec::new();
    let mut token = String::new();
    let mut before_refusal = String::new();

    loop {
        let result = harness
            .call("disassemble-function", ask(listing_budget, &token))
            .await;
        let page = answer(&result);
        assert!(text_of(&result).len() <= listing_budget);
        assert_eq!(listed(&page, "containingFunctions").len(), 1, "{page}");
        lines.extend(listed(&page, "lines").iter().cloned());
        if !listed(&page, "refusals").is_empty() {
            before_refusal = token.clone();
            refusals.extend(listed(&page, "refusals").iter().cloned());
        }
        match page.get("nextPageToken").and_then(Value::as_str) {
            Some(next) => token = next.to_owned(),
            None => break,
        }
        assert!(lines.len() + refusals.len() < 3, "{page}");
    }

    // The push of the text is refused by name; the pop and the return follow it.
    assert_eq!(refusals.len(), 1, "{refusals:?}");
    assert_eq!(
        refusals[0]["itemId"],
        json!(SMALL_IMAGE_TEXT_ADDRESS.to_string())
    );
    assert_eq!(lines.len(), 2, "{lines:?}");
    // The figures are those of the call: its budget, and the bytes that pass the line.
    assert_eq!(refusals[0]["limit"], json!(listing_budget.to_string()));
    let attempted: usize = refusals[0]["attempted"].as_str().unwrap().parse().unwrap();
    assert!(attempted > listing_budget, "{attempted}");
    let raised = harness
        .call("disassemble-function", ask(attempted, &before_refusal))
        .await;
    let page = answer(&raised);
    assert!(listed(&page, "refusals").is_empty(), "{page}");
    assert!(!listed(&page, "lines").is_empty(), "{page}");
    assert!(text_of(&raised).len() <= attempted);
}
