//! Resource evidence preserves depth and evaluation units through both contract projections.

use precision_contract::precision::analysis::v1::NativeResourceLimit;
use precision_contract_projection::SchemaProjector;
use protovalidate_buffa::Validate;
use serde_json::json;

use crate::support::contract_model;

#[test]
fn resource_units_agree_in_generated_validation_and_the_projected_schema() {
    let model = contract_model();
    let schema = SchemaProjector::new(&model)
        .message_schema("precision.analysis.v1.NativeResourceLimit")
        .unwrap();
    let validator = jsonschema::draft202012::new(&schema).unwrap();
    for (unit, accepted) in [
        ("bytes", true),
        ("entries", true),
        ("milliseconds", true),
        ("depth", true),
        ("steps", true),
        ("", false),
        ("levels", false),
        ("operations", false),
        ("unregistered", false),
    ] {
        let instance = json!({"name": "declared-resource", "unit": unit, "limit": "257"});
        let wire: NativeResourceLimit = serde_json::from_value(instance.clone()).unwrap();
        assert_eq!(wire.validate().is_ok(), accepted, "wire unit {unit}");
        assert_eq!(
            validator.is_valid(&instance),
            accepted,
            "schema unit {unit}"
        );
    }
}
