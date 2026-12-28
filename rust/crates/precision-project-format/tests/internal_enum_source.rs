//! Owned internal-tag decoding establishes the source adapter's conversion stages.
#![forbid(unsafe_code)]

use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, WireModel)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[wire(view = InternalView)]
enum Internal {
    Number { value: u16 },
    Wide { value: i128 },
}

#[test]
fn owned_internal_tag_and_buffered_numeric_stage_oracle() {
    for bytes in [
        br#"{"kind":"number","value":1}"#.as_slice(),
        br#"["number",1]"#,
        br#"{"value":"bad"}"#,
        br#"{"value":"bad","kind":"number","kind":"number"}"#,
        br#"{"value":"bad","kind":"unknown"}"#,
        br#"{"kind":"wide","value":-0}"#,
        br#"{"kind":"wide","value":1}"#,
        br#"{"kind":"wide","value":18446744073709551616}"#,
        br#"{"kind":"wide","value":170141183460469231731687303715884105727}"#,
    ] {
        let result = serde_json::from_slice::<Internal>(bytes);
        eprintln!(
            "owned internal {} => {result:?}",
            std::str::from_utf8(bytes).unwrap()
        );
    }
    assert!(matches!(
        serde_json::from_slice::<Internal>(br#"["number",1]"#).unwrap(),
        Internal::Number { value: 1 }
    ));
    assert_eq!(serde_json::from_slice::<i128>(b"-0").unwrap(), 0);
}

#[derive(Debug, Serialize, Deserialize, WireModel)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[wire(view = LenientView)]
enum Lenient {
    Number {
        value: u16,
    },
    UnsignedWide {
        value: u128,
    },
    DecimalWide {
        #[serde(with = "precision_decimal_integer::decimal_string")]
        value: i128,
    },
}

#[test]
fn generic_buffered_acquisition_numbers_and_depth_follow_actual_owned_semantics() {
    for bytes in [
        br#"{"kind":"unsigned_wide","value":0}"#.as_slice(),
        br#"{"kind":"unsigned_wide","value":1}"#,
        br#"{"kind":"unsigned_wide","value":340282366920938463463374607431768211455}"#,
    ] {
        let result = serde_json::from_slice::<Lenient>(bytes);
        eprintln!(
            "owned buffered u128 {} => {result:?}",
            std::str::from_utf8(bytes).unwrap()
        );
        assert!(result.is_err());
    }
    assert!(matches!(
        serde_json::from_slice::<Lenient>(
            br#"{"kind":"decimal_wide","value":"170141183460469231731687303715884105727"}"#
        )
        .unwrap(),
        Lenient::DecimalWide { value: i128::MAX }
    ));
    for spelling in ["-0", "1.0", "1e0", "18446744073709551616"] {
        let declared = format!("{{\"kind\":\"number\",\"value\":{spelling}}}");
        let ignored = format!("{{\"kind\":\"number\",\"value\":1,\"ignored\":{spelling}}}");
        let declared_result = serde_json::from_str::<Lenient>(&declared);
        let ignored_result = serde_json::from_str::<Lenient>(&ignored);
        eprintln!(
            "owned buffered numeric {spelling}: declared={declared_result:?}, ignored={ignored_result:?}"
        );
        assert!(declared_result.is_err());
        assert!(matches!(
            ignored_result.unwrap(),
            Lenient::Number { value: 1 }
        ));
    }
    let huge_exponent = format!(
        "{{\"kind\":\"number\",\"value\":1,\"ignored\":9e{}}}",
        "9".repeat(100_000)
    );
    let result = serde_json::from_str::<Lenient>(&huge_exponent);
    eprintln!(
        "owned generic ignored exponent bytes={} => {result:?}",
        huge_exponent.len()
    );
    assert!(matches!(result.unwrap(), Lenient::Number { value: 1 }));
    for depth in [126, 127, 128, 129, 10_000] {
        let bytes = format!(
            "{{\"kind\":\"number\",\"value\":1,\"ignored\":{}0{}}}",
            "[".repeat(depth),
            "]".repeat(depth)
        );
        let result = serde_json::from_str::<Lenient>(&bytes);
        eprintln!("owned generic content depth={depth} => {result:?}");
        if depth == 126 {
            assert!(matches!(result.unwrap(), Lenient::Number { value: 1 }));
        } else {
            assert_eq!(
                result.unwrap_err().classify(),
                serde_json::error::Category::Syntax
            );
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum BufferedMapOracle {
    Map {
        value: std::collections::BTreeMap<String, String>,
    },
}

#[test]
fn buffered_number_virtual_map_and_physical_depth_are_owned_oracles() {
    for (spelling, acquired) in [
        ("-0", "-0"),
        ("1.0", "1.0"),
        ("1e0", "1e+0"),
        ("1E-00", "1e-00"),
        ("1E+003", "1e+003"),
        ("18446744073709551616", "18446744073709551616"),
    ] {
        let input = format!("{{\"kind\":\"map\",\"value\":{spelling}}}");
        let decoded = serde_json::from_str::<BufferedMapOracle>(&input).unwrap();
        let BufferedMapOracle::Map { value } = decoded;
        eprintln!("owned numeric map {spelling} => {value:?}");
        assert_eq!(value.len(), 1);
        assert_eq!(value.get("$serde_json::private::Number").unwrap(), acquired);
    }
    for leaf in ["0", "1e0"] {
        for depth in [126, 127] {
            let input = format!(
                "{{\"kind\":\"number\",\"value\":1,\"ignored\":{}{leaf}{}}}",
                "[".repeat(depth),
                "]".repeat(depth)
            );
            let decoded = serde_json::from_str::<Lenient>(&input);
            eprintln!("owned numeric leaf={leaf} physical arrays={depth} => {decoded:?}");
            if depth == 126 {
                assert!(matches!(decoded.unwrap(), Lenient::Number { value: 1 }));
            } else {
                assert_eq!(
                    decoded.unwrap_err().classify(),
                    serde_json::error::Category::Syntax
                );
            }
        }
    }
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum IdentifierOracle {
    #[serde(skip_deserializing)]
    Skipped,
    Number {
        value: u16,
    },
    Unit,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum BufferedIdentifierOracle {
    Inner(IdentifierOracle),
}

#[test]
fn internal_identifier_ordinals_follow_filtered_variants_only_in_buffered_content() {
    let _ = IdentifierOracle::Skipped;
    for (bytes, expected) in [
        (
            br#"{"kind":0,"value":1}"#.as_slice(),
            IdentifierOracle::Number { value: 1 },
        ),
        (br#"{"kind":1}"#, IdentifierOracle::Unit),
    ] {
        assert!(serde_json::from_slice::<IdentifierOracle>(bytes).is_err());
        let BufferedIdentifierOracle::Inner(actual) =
            serde_json::from_slice::<BufferedIdentifierOracle>(bytes).unwrap();
        assert_eq!(actual, expected);
    }
    for bytes in [
        br#"{"kind":2}"#.as_slice(),
        br#"{"kind":-1}"#,
        br#"{"kind":0.0,"value":1}"#,
        br#"{"kind":0e0,"value":1}"#,
        br#"{"kind":18446744073709551616}"#,
    ] {
        let direct = serde_json::from_slice::<IdentifierOracle>(bytes);
        let buffered = serde_json::from_slice::<BufferedIdentifierOracle>(bytes);
        eprintln!(
            "identifier {} direct={direct:?} buffered={buffered:?}",
            std::str::from_utf8(bytes).unwrap()
        );
        assert!(direct.is_err());
        assert!(buffered.is_err());
    }
}

#[test]
fn internal_unit_payload_policy_is_distinct_from_named_deny_unknown_fields() {
    for bytes in [
        br#"{"kind":"unit","extra":{"x":[1]}}"#.as_slice(),
        br#"["unit"]"#,
    ] {
        let result = serde_json::from_slice::<IdentifierOracle>(bytes);
        eprintln!(
            "internal unit {} => {result:?}",
            std::str::from_utf8(bytes).unwrap()
        );
        assert_eq!(result.unwrap(), IdentifierOracle::Unit);
    }
    let tail_error =
        serde_json::from_slice::<IdentifierOracle>(br#"["unit",1,{"x":2}]"#).unwrap_err();
    eprintln!("internal unit nonempty tail => {tail_error}");
    assert_eq!(tail_error.classify(), serde_json::error::Category::Data);
    assert!(
        serde_json::from_slice::<IdentifierOracle>(br#"{"kind":"number","value":1,"extra":2}"#)
            .is_err()
    );
    assert!(serde_json::from_slice::<IdentifierOracle>(br#"["number",1,2]"#).is_err());
}

#[test]
fn tag_acquisition_order_precedes_later_generic_content_depth() {
    let deep = format!("{}0{}", "[".repeat(127), "]".repeat(127));
    for (input, category) in [
        (
            format!("{{\"kind\":\"unknown\",\"ordinary\":{deep}}}"),
            serde_json::error::Category::Data,
        ),
        (
            format!("{{\"ordinary\":{deep},\"kind\":\"unknown\"}}"),
            serde_json::error::Category::Syntax,
        ),
        (
            format!("{{\"kind\":\"number\",\"kind\":{deep}}}"),
            serde_json::error::Category::Data,
        ),
    ] {
        let error = serde_json::from_str::<IdentifierOracle>(&input).unwrap_err();
        eprintln!(
            "internal acquisition category {:?}: {error}",
            error.classify()
        );
        assert_eq!(error.classify(), category);
    }
}

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "$serde_json::private::Number")]
enum NumericRootOracle {
    #[serde(rename = "1e+0")]
    Exponent,
    #[serde(rename = "1.0")]
    Fraction,
    #[serde(rename = "-0")]
    NegativeZero,
    #[serde(rename = "18446744073709551616")]
    Wide,
}

#[test]
fn direct_internal_tag_can_be_acquired_from_a_virtual_numeric_map() {
    for (input, expected) in [
        ("1e0", NumericRootOracle::Exponent),
        ("1E0", NumericRootOracle::Exponent),
        ("1.0", NumericRootOracle::Fraction),
        ("-0", NumericRootOracle::NegativeZero),
        ("18446744073709551616", NumericRootOracle::Wide),
        (
            r#"{"$serde_json::private::Number":"1e+0"}"#,
            NumericRootOracle::Exponent,
        ),
    ] {
        let owned = serde_json::from_str::<NumericRootOracle>(input).unwrap();
        eprintln!("direct internal numeric root {input} => {owned:?}");
        assert_eq!(owned, expected);
    }
    for input in ["0", "1", "-1", "true", "null", r#""1e+0""#, "2e0"] {
        let error = serde_json::from_str::<NumericRootOracle>(input).unwrap_err();
        eprintln!("direct internal numeric refusal {input} => {error}");
        assert_eq!(error.classify(), serde_json::error::Category::Data);
    }
}
