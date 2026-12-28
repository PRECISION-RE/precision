use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

use precision_fixtures::finite_json;

#[derive(Debug, bon::Builder, Serialize, Deserialize, WireModel)]
#[serde(deny_unknown_fields)]
#[wire(view = DeclaredFieldsView)]
struct DeclaredFields {
    r#type: u8,
    #[serde(rename = "renamed-é")]
    value: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    optional: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sequence: Vec<u8>,
    #[serde(skip)]
    ignored: usize,
}

#[test]
fn declared_field_policies_match_the_actual_serde_representation() {
    for (optional, sequence) in [
        (None, vec![]),
        (Some(String::from("escaped\n𐐀")), vec![1, 2]),
    ] {
        let fixture = DeclaredFields::builder()
            .r#type(9)
            .value(7)
            .maybe_optional(optional)
            .sequence(sequence)
            .ignored(123)
            .build();
        let expected = serde_json::to_value(&fixture).unwrap();
        assert_eq!(finite_json(&fixture.wire_view()), expected);
        assert_eq!(fixture.ignored, 123);
    }
    let fixture: DeclaredFields = serde_json::from_str(r#"{"renamed-é":7,"type":9}"#).unwrap();
    assert_eq!(
        finite_json(&fixture),
        serde_json::json!({"renamed-é":7,"type":9})
    );
}
