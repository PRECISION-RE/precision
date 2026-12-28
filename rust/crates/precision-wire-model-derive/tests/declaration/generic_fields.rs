use precision_wire_model_derive::WireModel;
use serde::Serialize;

use precision_fixtures::finite_json;

#[derive(Debug, Serialize, WireModel)]
#[wire(view = GenericFieldsView)]
struct GenericFields<T = String>
where
    T: Ord,
{
    values: Vec<T>,
}

fn assert_copy<T: Copy>(_: T) {}

#[test]
fn declared_generic_bounds_defaults_and_borrowed_views_are_preserved() {
    let fixture = GenericFields {
        values: vec![String::from("é"), String::from("𐐀")],
    };
    let view = fixture.wire_view();
    assert_copy(view);
    for _ in 0..2 {
        assert_eq!(finite_json(&view), serde_json::to_value(&fixture).unwrap());
    }
    let numeric = GenericFields {
        values: vec![0u32, 1, u32::MAX],
    };
    assert_eq!(
        finite_json(&numeric),
        serde_json::to_value(&numeric).unwrap()
    );
}
