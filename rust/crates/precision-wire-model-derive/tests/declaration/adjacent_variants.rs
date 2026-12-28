use precision_wire_model_derive::WireModel;
use serde::Serialize;

use precision_fixtures::finite_json;

#[derive(Debug, Serialize, WireModel)]
#[serde(tag = "tag-é", content = "payload", rename_all = "snake_case")]
#[wire(view = AdjacentVariantsView)]
enum AdjacentVariants {
    Empty,
    #[serde(rename = "actual-name")]
    Value(String),
}

#[test]
fn adjacent_unit_and_newtype_variants_preserve_tag_and_content_names() {
    for fixture in [
        AdjacentVariants::Empty,
        AdjacentVariants::Value(String::from("escaped\n𐐀")),
    ] {
        assert_eq!(
            finite_json(&fixture.wire_view()),
            serde_json::to_value(&fixture).unwrap()
        );
    }
}
