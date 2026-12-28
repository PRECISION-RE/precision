//! Canonical record and identity bytes against an independent RFC 8785 encoder.

use std::{convert::Infallible, ops::ControlFlow};

use precision_project_format::{
    EmissionError, EmissionMode, StoredRootError, encode_identity, encode_record, encode_scoped,
    open_stored_root,
};
use precision_resource_bounds::{ResourceBounds, ScopedMemory};
use serde::Serialize;

#[derive(Serialize)]
struct Fixture {
    producer_version: &'static str,
    function_name: &'static str,
    entry: u64,
    entries: Vec<Entry>,
    flags: Vec<bool>,
    note: &'static str,
}

#[derive(Serialize)]
struct Entry {
    offset: u64,
    kind: &'static str,
}

/// Bytes an independent RFC 8785 encoder writes for the fixture, with the producer version fixed at 0.0.13.
const INDEPENDENT_CANONICAL_BYTES: &str = r#"{"entries":[{"kind":"call","offset":16},{"kind":"indirect","offset":5}],"entry":4198400,"flags":[true,false],"function_name":"entry_main","note":"quote \" and backslash \\ kept","producer_version":"0.0.13"}"#;

fn fixture() -> Fixture {
    Fixture {
        producer_version: "0.0.13",
        function_name: "entry_main",
        entry: 4_198_400,
        entries: vec![
            Entry {
                offset: 16,
                kind: "call",
            },
            Entry {
                offset: 5,
                kind: "indirect",
            },
        ],
        flags: vec![true, false],
        note: r#"quote " and backslash \ kept"#,
    }
}

#[test]
fn canonical_record_bytes_match_an_independent_encoder() {
    assert_eq!(
        encode_record(&fixture()).unwrap(),
        INDEPENDENT_CANONICAL_BYTES.as_bytes()
    );
}

#[test]
fn identity_bytes_match_an_independent_encoder() {
    assert_eq!(
        encode_identity(&fixture()).unwrap(),
        INDEPENDENT_CANONICAL_BYTES.as_bytes()
    );
}

/// Serializes an object whose member `name` is written twice; the first value is the member kept.
struct RepeatedName;

impl Serialize for RepeatedName {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut fields = serializer.serialize_struct("RepeatedName", 2)?;
        fields.serialize_field("name", "first")?;
        fields.serialize_field("name", "second")?;
        fields.end()
    }
}

#[derive(Serialize)]
struct Duplicates {
    alpha: RepeatedName,
    beta: Vec<u64>,
}

/// Serializes a map whose key `dup` is written twice, with the first value kept.
struct MapMembers;

impl Serialize for MapMembers {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let pairs = [
            ("a", "ascii"),
            ("\u{e9}", "e-acute"),
            ("\u{1F600}", "emoji"),
            ("\u{FFFD}", "replacement"),
            ("dup", "first"),
            ("dup", "second"),
        ];
        let mut map = serializer.serialize_map(Some(pairs.len()))?;
        for (key, value) in pairs {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

#[derive(Serialize)]
struct Strings {
    controls: &'static str,
    quote: &'static str,
    backslash: &'static str,
    accents: &'static str,
    emoji: &'static str,
    del: &'static str,
}

#[derive(Serialize)]
struct Numbers {
    zero: u64,
    minus_one: i64,
    max_safe: u64,
    fraction: f64,
    tenth: f64,
    large: f64,
}

const DUPLICATES: &str = "{\"alpha\":{\"name\":\"first\"},\"beta\":[1,2]}";
const MAP_MEMBERS: &str =
    "{\"a\":\"ascii\",\"dup\":\"first\",\"é\":\"e-acute\",\"😀\":\"emoji\",\"�\":\"replacement\"}";
const STRINGS: &str = "{\"accents\":\"é\",\"backslash\":\"\\\\\",\"controls\":\"\\u0001\\u001f\\t\\n\\r\\b\\f\",\"del\":\"\u{7f}\",\"emoji\":\"😀\",\"quote\":\"\\\"\"}";
const NUMBERS: &str = "{\"fraction\":1.5,\"large\":1e+21,\"max_safe\":9007199254740991,\"minus_one\":-1,\"tenth\":0.1,\"zero\":0}";

#[test]
fn duplicate_members_keep_the_first_value_in_records_and_identities() {
    let value = Duplicates {
        alpha: RepeatedName,
        beta: vec![1, 2],
    };
    assert_eq!(encode_record(&value).unwrap(), DUPLICATES.as_bytes());
    assert_eq!(encode_identity(&value).unwrap(), DUPLICATES.as_bytes());
}

#[test]
fn map_members_sort_by_utf16_units_and_keep_the_first_duplicate() {
    assert_eq!(encode_record(&MapMembers).unwrap(), MAP_MEMBERS.as_bytes());
    assert_eq!(
        encode_identity(&MapMembers).unwrap(),
        MAP_MEMBERS.as_bytes()
    );
}

#[test]
fn strings_escape_controls_quotes_and_backslashes_and_keep_non_ascii_raw() {
    let value = Strings {
        controls: "\u{1}\u{1f}\t\n\r\u{8}\u{c}",
        quote: "\"",
        backslash: "\\",
        accents: "\u{e9}",
        emoji: "\u{1F600}",
        del: "\u{7f}",
    };
    assert_eq!(encode_record(&value).unwrap(), STRINGS.as_bytes());
    assert_eq!(encode_identity(&value).unwrap(), STRINGS.as_bytes());
}

#[test]
fn scoped_emission_preserves_every_control_character_escape() {
    for code in 0..0x20 {
        let text = char::from_u32(code).unwrap().to_string();
        let expected = encode_record(&text).unwrap();
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert_eq!(encode_scoped(&text, mode).unwrap(), expected);
        }
    }
}

#[test]
fn numbers_follow_the_es6_double_form_for_records_and_identities() {
    let value = Numbers {
        zero: 0,
        minus_one: -1,
        max_safe: 9_007_199_254_740_991,
        fraction: 1.5,
        tenth: 0.1,
        large: 1e21,
    };
    assert_eq!(encode_record(&value).unwrap(), NUMBERS.as_bytes());
    assert_eq!(encode_identity(&value).unwrap(), NUMBERS.as_bytes());
}

#[test]
fn opened_record_certifies_identity_bytes_after_validation_releases_its_projection() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    for value in [0_u64, 1, 9_007_199_254_740_991] {
        let record = encode_record(&value).unwrap();
        let identity = encode_identity(&value).unwrap();
        let ControlFlow::Continue(row) =
            open_stored_root::<u64, _>(&record, EmissionMode::Record, &memory).unwrap()
        else {
            panic!("canonical record verification stopped");
        };
        assert_eq!(memory.retained_bytes(), 32);
        assert!(std::ptr::eq(row.memory(), &raw const memory));
        assert_eq!(row.identity_bytes(), identity);
        let replay = row.replay(&mut |_, value| {
            assert_eq!(
                encode_scoped(value, EmissionMode::Identity).unwrap(),
                identity
            );
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        });
        assert_eq!(replay.unwrap(), precision_wire_model::Projection::Completed);
        assert_eq!(memory.retained_bytes(), 32);
    }
    assert!(matches!(
        open_stored_root::<u64, _>(b" 0", EmissionMode::Record, &memory),
        Err(StoredRootError::NotCanonical)
    ));
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn scoped_modes_share_widened_binary32_bytes_and_refusals() {
    for value in [
        0.1_f32,
        f32::from_bits(1),
        f32::MIN_POSITIVE,
        f32::MAX,
        -0.0,
    ] {
        let record = encode_record(&value).unwrap();
        assert_eq!(record, encode_identity(&value).unwrap());
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert_eq!(encode_scoped(&value, mode).unwrap(), record);
        }
    }
    for value in [f32::NAN, f32::NEG_INFINITY, f32::INFINITY] {
        for mode in [EmissionMode::Record, EmissionMode::Identity] {
            assert!(matches!(
                encode_scoped(&value, mode),
                Err(EmissionError::NonFiniteNumber)
            ));
        }
    }
}
