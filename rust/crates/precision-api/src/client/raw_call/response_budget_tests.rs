use super::*;
use precision_contract::precision::analysis::v1::RecomputeSelectedAnalysisRequest;
use precision_contract_projection::{DescriptorModel, ResponseBudgetField};

fn field() -> ResponseBudgetField {
    let model = DescriptorModel::from_bytes(precision_contract::DESCRIPTOR_SET).unwrap();
    let operation = model.operations().unwrap().into_iter().find(|operation|
        operation.full_name() == "precision.analysis.v1.NativeAnalysisService.RecomputeSelectedAnalysisWithResponseBudget").unwrap();
    assert!(!model.is_paged(&operation));
    model.response_budget_field(&operation).unwrap()
}

#[test]
fn response_offer_matches_the_actual_generated_request_codec() {
    let field = field();
    let numeric =
        serde_json::from_str::<RecomputeSelectedAnalysisRequest>(r#"{"maxResponseBytes":1e1}"#);
    assert!(
        numeric.is_ok(),
        "actual generated numeric exponent: {numeric:?}"
    );
    for body in [
        "{}",
        r#"{"maxResponseBytes":null}"#,
        r#"{"max_response_bytes":null}"#,
        r#"{"maxResponseBytes":"0"}"#,
        r#"{"max_response_bytes":0}"#,
        r#"{"maxResponseBytes":"1e1"}"#,
        r#"{"maxResponseBytes":1e1}"#,
        r#"{"max_response_bytes":"18446744073709551615"}"#,
        r#"{"maxResponseBytes":18446744073709551615}"#,
        r#"{"maxResponseBytes":true}"#,
        r#"{"maxResponseBytes":-1}"#,
        r#"{"maxResponseBytes":1.5}"#,
        r#"{"maxResponseBytes":"18446744073709551616"}"#,
        r#"{"maxResponseBytes":"2","max_response_bytes":"1"}"#,
        r#"{"maxResponseBytes":null,"max_response_bytes":"2"}"#,
        r#"{"maxResponseBytes":"2","maxResponseBytes":"1"}"#,
    ] {
        let actual = serde_json::from_str::<RecomputeSelectedAnalysisRequest>(body);
        let prepared = field.with_offer(body, 73).unwrap();
        if let Ok(request) = actual {
            let expected = request.max_response_bytes.unwrap_or(73).min(73);
            assert_eq!(prepared.offered_bytes(), Some(expected), "{body}");
            let projected: RecomputeSelectedAnalysisRequest =
                serde_json::from_str(prepared.body()).unwrap();
            assert_eq!(projected.max_response_bytes, Some(expected));
        } else {
            assert_eq!(prepared.offered_bytes(), None, "{body}");
            assert_eq!(prepared.body(), body);
        }
    }
}

#[test]
fn zero_response_offer_is_typed_before_local_dispatch() {
    let field = field();
    let bounds = ResourceBounds::builder()
        .api_response_size_bytes(73)
        .build();
    for body in [r#"{"maxResponseBytes":"0"}"#, r#"{"max_response_bytes":0}"#] {
        assert!(matches!(
            RawCall::with_response_budget(body, &field, &bounds),
            Err(CallFailure::ResponseOfferZero {
                bound: ResourceBound::ApiResponseSize
            })
        ));
    }
    let zero = ResourceBounds::builder().api_response_size_bytes(0).build();
    assert!(matches!(
        RawCall::with_response_budget("{}", &field, &zero),
        Err(CallFailure::ResponseOfferZero { .. })
    ));
    let null =
        RawCall::with_response_budget(r#"{"max_response_bytes":null}"#, &field, &bounds).unwrap();
    assert_eq!(
        serde_json::from_str::<RecomputeSelectedAnalysisRequest>(&null)
            .unwrap()
            .max_response_bytes,
        Some(73)
    );
}

#[test]
fn response_offer_preserves_generated_unknown_field_acceptance() {
    let field = field();
    for body in [
        r#"{"maxResponseBytes":"200","futureField":1}"#,
        r#"{"futureField":{"nested":[1,true]}}"#,
        r#"{"max_response_bytes":null,"futureField":1}"#,
        r#"{"maxResponseBytes":"0","futureField":1}"#,
    ] {
        let request = serde_json::from_str::<RecomputeSelectedAnalysisRequest>(body).unwrap();
        let expected = request.max_response_bytes.unwrap_or(73).min(73);
        let prepared = field.with_offer(body, 73).unwrap();
        assert_eq!(prepared.offered_bytes(), Some(expected), "{body}");
        let projected: RecomputeSelectedAnalysisRequest =
            serde_json::from_str(prepared.body()).unwrap();
        assert_eq!(projected.max_response_bytes, Some(expected));
    }
}
