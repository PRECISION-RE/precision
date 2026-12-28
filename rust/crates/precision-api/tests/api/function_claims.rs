//! What disputed and two-stage facts about one function answer.

use precision_contract::precision::annotation::v1::ReturnBehavior;
use precision_contract::precision::query::v1::{ContainingFunctionRequest, ListFunctionsRequest};

use crate::support::human;
use crate::support::queries::{Analysed, boundaries, file, json, no_return, queried, runtime};
use crate::support::query_images::*;

async fn listed(analysed: &Analysed) -> serde_json::Value {
    json(
        &analysed
            .queries()
            .list_functions(ListFunctionsRequest {
                input: analysed.input.clone(),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned(),
    )
}

fn function(listing: &serde_json::Value, entry: u64) -> serde_json::Value {
    let written = entry.to_string();
    listing["functions"]
        .as_array()
        .and_then(|functions| {
            functions
                .iter()
                .find(|function| function["entry"] == written)
        })
        .cloned()
        .unwrap_or_else(|| panic!("no function {entry} in {listing}"))
}

async fn containing(analysed: &Analysed, address: u64) -> serde_json::Value {
    json(
        &analysed
            .queries()
            .containing_function(ContainingFunctionRequest {
                input: analysed.input.clone(),
                address: queried(&runtime(address)).into(),
                ..Default::default()
            })
            .await
            .unwrap()
            .into_owned(),
    )
}

/// The listing and the containing-function query identify the same contested body.
fn assert_contested_coverage(
    listing: &serde_json::Value,
    containing: &serde_json::Value,
    first: &str,
    second: &str,
) {
    let holder = function(containing, UNDECODED);
    assert_eq!(listing["coverage"], "ROW_SUPPORT_CONTESTED", "{listing}");
    assert_eq!(holder["support"], "ROW_SUPPORT_CONTESTED", "{holder}");
    let mut expected = [first.to_owned(), second.to_owned()];
    expected.sort_unstable();
    for field in [&listing["coverageClaimIds"], &holder["claimIds"]] {
        let mut claims: Vec<String> = serde_json::from_value(field.clone()).unwrap();
        claims.sort_unstable();
        assert_eq!(claims, expected);
    }
}

#[tokio::test]
async fn tied_coverages_at_an_entry_the_report_lacks_are_listed_as_contested() {
    let analysed = Analysed::new(&reference_image()).await;
    let first = analysed
        .decide_as(
            &human("cli", "alice"),
            runtime(UNDECODED),
            boundaries(runtime(UNDECODED), 4),
        )
        .await;
    let second = analysed
        .decide_as(
            &human("cli", "bob"),
            runtime(UNDECODED),
            boundaries(runtime(UNDECODED), 8),
        )
        .await;

    let entry = function(&listed(&analysed).await, UNDECODED);
    let holder = containing(&analysed, UNDECODED + 6).await;

    assert_contested_coverage(&entry, &holder, &first, &second);
}

#[tokio::test]
async fn the_coverages_of_two_stages_of_one_entry_are_both_stated() {
    let analysed = Analysed::new(&reference_image()).await;
    let at_runtime = analysed
        .decide(runtime(UNDECODED), boundaries(runtime(UNDECODED), 4))
        .await;
    let at_file = analysed
        .decide(file(UNDECODED), boundaries(file(UNDECODED), 8))
        .await;

    let entry = function(&listed(&analysed).await, UNDECODED);
    let holder = containing(&analysed, UNDECODED + 2).await;

    assert_contested_coverage(&entry, &holder, &at_runtime, &at_file);
}

#[tokio::test]
async fn the_return_properties_of_two_stages_of_one_entry_are_both_stated() {
    let analysed = Analysed::new(&reference_image()).await;
    let at_runtime = analysed
        .decide(
            runtime(CALLEE),
            no_return(ReturnBehavior::RETURN_BEHAVIOR_RETURNS),
        )
        .await;
    let at_file = analysed
        .decide(
            file(CALLEE),
            no_return(ReturnBehavior::RETURN_BEHAVIOR_DOES_NOT_RETURN),
        )
        .await;
    analysed.analyse(None).await;

    let entry = function(&listed(&analysed).await, CALLEE);

    let returns = entry["returns"].as_array().unwrap();
    assert_eq!(returns.len(), 2);
    for (stage, behavior, claim) in [
        (
            "IMAGE_STAGE_RUNTIME_IMAGE",
            "RETURN_BEHAVIOR_RETURNS",
            at_runtime,
        ),
        (
            "IMAGE_STAGE_FILE_IMAGE",
            "RETURN_BEHAVIOR_DOES_NOT_RETURN",
            at_file,
        ),
    ] {
        let reply = returns
            .iter()
            .find(|row| row["stage"] == stage)
            .unwrap_or_else(|| panic!("no return at {stage} in {entry}"));
        assert_eq!(reply["support"], "ROW_SUPPORT_CLAIM", "{reply}");
        assert_eq!(reply["behavior"], behavior, "{reply}");
        assert_eq!(reply["claimIds"], serde_json::json!([claim]), "{reply}");
    }
}
