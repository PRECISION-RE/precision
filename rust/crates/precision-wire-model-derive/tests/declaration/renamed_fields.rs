use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

use precision_fixtures::finite_json;

#[derive(Debug, Serialize, Deserialize, WireModel)]
#[serde(rename_all(serialize = "kebab-case", deserialize = "camelCase"))]
#[wire(view = RenamedFieldsView)]
struct RenamedFields {
    first_value: u8,
    #[serde(rename(serialize = "wire-é", deserialize = "input-é"))]
    special_value: String,
    r#type: u8,
}

#[test]
fn normalized_names_match_real_serde_directional_and_container_rules() {
    let fixture: RenamedFields =
        serde_json::from_str(r#"{"firstValue":7,"input-é":"escaped\n𐐀","type":9}"#).unwrap();
    let expected = serde_json::to_value(&fixture).unwrap();
    assert_eq!(
        expected,
        serde_json::json!({"first-value":7,"wire-é":"escaped\n𐐀","type":9})
    );
    assert_eq!(finite_json(&fixture.wire_view()), expected);
}
