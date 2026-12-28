use precision_wire_model_derive::WireModel;
use serde::Serialize;

use precision_fixtures::finite_json;

#[derive(Debug, Serialize, WireModel)]
#[wire(view = DecimalFieldsView)]
struct DecimalFields {
    #[serde(with = "precision_decimal_integer::decimal_string")]
    unsigned: u64,
    #[serde(with = "precision_decimal_integer::decimal_string")]
    count: usize,
    #[serde(with = "precision_decimal_integer::decimal_string")]
    signed: i128,
    #[serde(with = "precision_decimal_integer::decimal_string")]
    wide: u128,
}

#[test]
fn audited_decimal_fields_preserve_the_actual_explicit_string_hook() {
    for (unsigned, count, signed, wide) in [
        (0, 0, 0, 0),
        (1, 1, -1, 1),
        (u64::MAX, usize::MAX, i128::MIN, u128::MAX),
        (9_007_199_254_740_992, 127, i128::MAX, 128),
    ] {
        let fixture = DecimalFields {
            unsigned,
            count,
            signed,
            wide,
        };
        for _ in 0..2 {
            assert_eq!(
                finite_json(&fixture.wire_view()),
                serde_json::to_value(&fixture).unwrap()
            );
        }
    }
}

#[derive(Debug, Serialize, WireModel)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[wire(view = DecimalPayloadView)]
enum DecimalPayload {
    Counted {
        #[serde(with = "precision_decimal_integer::decimal_string")]
        count: u128,
    },
}

#[test]
fn nested_decimal_payload_fields_serialize_through_the_member_callback() {
    for count in [0, 1, 9_007_199_254_740_993, u128::MAX] {
        let fixture = DecimalPayload::Counted { count };
        for _ in 0..2 {
            assert_eq!(
                finite_json(&fixture.wire_view()),
                serde_json::to_value(&fixture).unwrap()
            );
        }
    }
}
