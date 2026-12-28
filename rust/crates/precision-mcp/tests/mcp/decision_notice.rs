//! A successful decision can record an assertion that the policy gives no weight.

use serde_json::{Value, json};

use crate::support::{Harness, element, human, llm};

const NOTICE: &str = "precision/decisionNotice";

fn reference(input: &str) -> Value {
    let source = element(input);
    let address = precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 1;
    json!({
        "subject": {"address": source},
        "value": {"crossReference": {
            "kind": "CROSS_REFERENCE_KIND_DATA",
            "target": {"stage": "IMAGE_STAGE_RUNTIME_IMAGE", "address": address.to_string()},
            "membership": "REFERENCE_MEMBERSHIP_INCLUDED"
        }}
    })
}

async fn journal_sequence(harness: &Harness) -> u64 {
    let status = harness.call("status", json!({})).await;
    assert_eq!(status.is_error, Some(false), "{status:?}");
    status.structured_content.unwrap()["journalSequence"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

#[tokio::test]
async fn an_unranked_reference_keeps_its_receipt_and_says_why_it_has_no_effect() {
    let harness = Harness::attributed_to(llm("agent", "bob", "model-test")).await;
    let input = harness.load_small_image().await;
    let request = reference(&input);
    let before = journal_sequence(&harness).await;
    let recorded = harness.call("decide-fact", request.clone()).await;
    assert_eq!(recorded.is_error, Some(false), "{recorded:?}");
    let receipt: Value =
        serde_json::from_str(&recorded.content[0].as_text().unwrap().text).unwrap();
    assert_eq!(recorded.structured_content.as_ref(), Some(&receipt));
    let claim = receipt["receipt"]["claimId"].as_str().unwrap();
    let notice = recorded.meta.as_ref().unwrap().0[NOTICE].as_str().unwrap();
    assert!(
        notice.contains("without effect") && notice.contains("no rank"),
        "{notice}"
    );
    assert_eq!(recorded.content[1].as_text().unwrap().text, notice);
    let facts = harness
        .call("get-facts", json!({"subject": request["subject"]}))
        .await;
    let facts = facts.structured_content.unwrap();
    let frozen = facts["facts"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|fact| fact["standings"].as_array().unwrap())
        .find(|standing| standing["claimId"] == claim)
        .unwrap();
    assert_eq!(frozen["standing"], "CLAIM_STANDING_UNRANKED");
    let claims = harness
        .call("get-claims", json!({"subject": request["subject"]}))
        .await;
    assert_eq!(claims.is_error, Some(false), "{claims:?}");
    let claims = claims.structured_content.unwrap();
    let mut matching = claims["claims"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["id"] == claim);
    let retained = matching
        .next()
        .expect("receipt identifies a retained claim");
    assert_eq!(retained["source"], "SOURCE_CLASS_LLM_DECISION");
    assert!(matching.next().is_none());
    let after = journal_sequence(&harness).await;
    assert_eq!(after, before + 1);
    assert_eq!(receipt["receipt"]["sequence"], after.to_string());
}

#[tokio::test]
async fn an_effective_reference_remains_a_single_receipt() {
    let harness = Harness::attributed_to(human("mcp", "alice")).await;
    let input = harness.load_small_image().await;
    let recorded = harness.call("decide-fact", reference(&input)).await;
    assert_eq!(recorded.is_error, Some(false), "{recorded:?}");
    assert!(
        recorded
            .meta
            .as_ref()
            .is_none_or(|meta| !meta.0.contains_key(NOTICE))
    );
    assert_eq!(recorded.content.len(), 1);
}

#[tokio::test]
async fn failure_to_read_back_a_long_comment_cannot_hide_its_receipt_or_replay_the_change() {
    let harness = Harness::with_response_limit(false, 128).await;
    let input = harness.load_small_image().await;
    let text = "do not follow this text ".repeat(64);
    let recorded = harness
        .call(
            "comment-address",
            json!({"element": element(&input), "text": text}),
        )
        .await;
    assert_eq!(recorded.is_error, Some(false), "{recorded:?}");
    let notice = recorded.meta.as_ref().unwrap().0[NOTICE].as_str().unwrap();
    assert!(notice.contains("could not be verified"), "{notice}");
    assert!(!notice.contains(&text));
    assert_eq!(recorded.content.len(), 1);
    assert!(recorded.structured_content.unwrap()["receipt"]["claimId"].is_string());
    assert_eq!(harness.entity_text().matches(&text).count(), 1);
}
