use super::RawCall;
use precision_resource_bounds::ResourceBounds;
use serde_json::{Value, json};

#[test]
fn explicit_numeric_and_protojson_string_budgets_are_coerced_to_the_client_limit() {
    let bounds = ResourceBounds::builder()
        .api_response_size_bytes(640)
        .build();
    for offered in [json!(1000), json!("1000")] {
        let body = json!({ "maxPageBytes": offered }).to_string();
        let bounded: Value =
            serde_json::from_str(&RawCall::with_page_budget(&body, &bounds)).unwrap();
        assert_eq!(bounded["maxPageBytes"], json!(640));
    }
}

#[test]
fn smaller_numeric_and_protojson_string_budgets_stay_smaller() {
    let bounds = ResourceBounds::builder()
        .api_response_size_bytes(640)
        .build();
    for offered in [json!(320), json!("320")] {
        let body = json!({ "maxPageBytes": offered }).to_string();
        let bounded: Value =
            serde_json::from_str(&RawCall::with_page_budget(&body, &bounds)).unwrap();
        assert_eq!(bounded["maxPageBytes"], offered);
    }
}

#[test]
fn the_generated_page_decoder_and_the_offered_limit_agree() {
    use precision_contract::precision::analysis::v1::ListNativeSelectionsRequest;

    let bounds = ResourceBounds::builder()
        .api_response_size_bytes(640)
        .build();
    for body in [
        "{}",
        r#"{"maxPageBytes":null}"#,
        r#"{"max_page_bytes":null}"#,
        r#"{"max_page_bytes":"0"}"#,
        r#"{"max_page_bytes":"18446744073709551615","pageSize":4}"#,
        r#"{"max_page_bytes":641,"page_token":"next"}"#,
        r#"{"max_page_bytes":1e2}"#,
        r#"{"maxPageBytes":"1e3"}"#,
        r#"{"maxPageBytes":1.5}"#,
        r#"{"max_page_bytes":true}"#,
        r#"{"max_page_bytes":"18446744073709551616"}"#,
        r#"{"maxPageBytes":20,"max_page_bytes":10}"#,
        r#"{"max_page_bytes":null,"maxPageBytes":20}"#,
        r#"{"maxPageBytes":20,"maxPageBytes":10}"#,
    ] {
        let actual = serde_json::from_str::<ListNativeSelectionsRequest>(body);
        let prepared = RawCall::with_page_budget(body, &bounds);
        if let Ok(mut expected) = actual {
            assert_eq!(
                RawCall::offered_page_bytes(body),
                expected.max_page_bytes,
                "{body}"
            );
            expected.max_page_bytes = Some(expected.max_page_bytes.unwrap_or(640).min(640));
            let projected: ListNativeSelectionsRequest = serde_json::from_str(&prepared).unwrap();
            assert_eq!(projected, expected, "{body}");
        } else {
            assert_eq!(prepared, body, "{body}");
        }
    }
}

#[test]
fn resuming_replaces_the_original_token_even_when_it_used_the_proto_spelling() {
    use precision_contract::precision::analysis::v1::ListNativeSelectionsRequest;

    let body = r#"{"page_token":"first","max_page_bytes":"17"}"#;
    assert_eq!(RawCall::page_token(body).as_deref(), Some("first"));
    let resumed = RawCall::with_page_token(body, "second");
    let request: ListNativeSelectionsRequest = serde_json::from_str(&resumed).unwrap();
    assert_eq!(request.page_token, "second");
    assert_eq!(request.max_page_bytes, Some(17));
}

#[test]
fn malformed_requests_reach_the_server_unchanged_and_absence_gets_the_limit() {
    let bounds = ResourceBounds::builder()
        .api_response_size_bytes(640)
        .build();
    for body in ["{", "[]", "null"] {
        assert_eq!(RawCall::with_page_budget(body, &bounds), body);
    }
    let bounded: Value = serde_json::from_str(&RawCall::with_page_budget("{}", &bounds)).unwrap();
    assert_eq!(bounded["maxPageBytes"], json!(640));
    for offered in [json!("invalid"), json!(-1), json!({})] {
        let body = json!({ "maxPageBytes": offered }).to_string();
        let bounded: Value =
            serde_json::from_str(&RawCall::with_page_budget(&body, &bounds)).unwrap();
        assert_eq!(bounded["maxPageBytes"], offered);
    }
}
