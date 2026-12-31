use std::cell::Cell;
use std::collections::BTreeMap;

use proptest::prelude::*;
use serde::ser::{
    SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
    SerializeTupleStruct, SerializeTupleVariant,
};
use serde::{Serialize, Serializer};

use super::{Verification, write_canonical};
use crate::codec::content_walk::visit_values;
use crate::codec::first_members::retain_first_members;
use crate::codec::safe_integer::refuse_unsafe_integers;
use crate::codec::{RecordError, encode_record};

/// The canonical form as RFC 8785 is applied to a whole tree of the record, which the written form must equal.
fn from_a_tree<T: Serialize + ?Sized>(record: &T) -> Result<Vec<u8>, RecordError> {
    let mut captured = serde_content::Serializer::new()
        .human_readable()
        .serialize(record)
        .map_err(RecordError::Capture)?;
    refuse_unsafe_integers(&mut captured)?;
    refuse_unsafe_generic_integers(&mut captured)?;
    retain_first_members(&mut captured)?;
    serde_json_canonicalizer::to_vec(&captured).map_err(RecordError::Encode)
}

/// The integers a generic value carries as text, refused beyond the safe range as the typed ones are.
fn refuse_unsafe_generic_integers(
    captured: &mut serde_content::Value<'_>,
) -> Result<(), RecordError> {
    visit_values(captured, &mut |value| {
        let serde_content::Value::Struct(object) = value else {
            return Ok(());
        };
        let serde_content::Data::Struct { fields } = &object.data else {
            return Ok(());
        };
        if let [(name, serde_content::Value::String(text))] = fields.as_slice()
            && name == "$serde_json::private::Number"
            && !text.contains(['.', 'e', 'E'])
            && text
                .parse::<i128>()
                .map_or(true, |integer| integer.unsigned_abs() > (1 << 53) - 1)
        {
            return Err(RecordError::NotCanonical);
        }
        Ok(())
    })
}

/// Member names whose order by bytes, by characters and by UTF-16 code units differ.
const NAMES: [&str; 9] = [
    "a",
    "b",
    "A",
    "ab",
    "",
    "\u{e000}",
    "\u{10000}",
    "\"\\\n\u{1}\u{7f}é",
    "zebra",
];

#[derive(Debug, Clone)]
enum Key {
    Text(&'static str),
    Unsigned(u64),
    Signed(i128),
    Float(f64),
    Flag(bool),
    Character(char),
    Nothing,
}

impl Serialize for Key {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Text(value) => serializer.serialize_str(value),
            Self::Unsigned(value) => serializer.serialize_u64(*value),
            Self::Signed(value) => serializer.serialize_i128(*value),
            Self::Float(value) => serializer.serialize_f64(*value),
            Self::Flag(value) => serializer.serialize_bool(*value),
            Self::Character(value) => serializer.serialize_char(*value),
            Self::Nothing => serializer.serialize_unit(),
        }
    }
}

/// A value of every kind a serializer is asked to write.
#[derive(Debug, Clone)]
enum Node {
    Unit,
    Flag(bool),
    Character(char),
    Signed(i64),
    Unsigned(u64),
    Wide(i128),
    WideUnsigned(u128),
    Single(f32),
    Double(f64),
    Text(String),
    Bytes(Vec<u8>),
    Number(serde_json::Number),
    Absent,
    Present(Box<Node>),
    Newtype(Box<Node>),
    Sequence(Vec<Node>),
    Tuple(Vec<Node>),
    TupleStruct(Vec<Node>),
    UnitVariant(&'static str),
    NewtypeVariant(&'static str, Box<Node>),
    TupleVariant(&'static str, Vec<Node>),
    StructVariant(&'static str, Vec<(&'static str, Node)>),
    Struct(Vec<(&'static str, Node)>),
    Map(Vec<(Key, Node)>),
}

impl Serialize for Node {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Unit => serializer.serialize_unit_struct("Unit"),
            Self::Flag(value) => serializer.serialize_bool(*value),
            Self::Character(value) => serializer.serialize_char(*value),
            Self::Signed(value) => serializer.serialize_i64(*value),
            Self::Unsigned(value) => serializer.serialize_u64(*value),
            Self::Wide(value) => serializer.serialize_i128(*value),
            Self::WideUnsigned(value) => serializer.serialize_u128(*value),
            Self::Single(value) => serializer.serialize_f32(*value),
            Self::Double(value) => serializer.serialize_f64(*value),
            Self::Text(value) => serializer.serialize_str(value),
            Self::Bytes(value) => serializer.serialize_bytes(value),
            Self::Number(value) => value.serialize(serializer),
            Self::Absent => serializer.serialize_none(),
            Self::Present(value) => serializer.serialize_some(value),
            Self::Newtype(value) => serializer.serialize_newtype_struct("Newtype", value),
            Self::Sequence(values) => {
                let mut sequence = serializer.serialize_seq(Some(values.len()))?;
                for value in values {
                    sequence.serialize_element(value)?;
                }
                sequence.end()
            }
            Self::Tuple(values) => {
                let mut tuple = serializer.serialize_tuple(values.len())?;
                for value in values {
                    tuple.serialize_element(value)?;
                }
                tuple.end()
            }
            Self::TupleStruct(values) => {
                let mut tuple = serializer.serialize_tuple_struct("Tuple", values.len())?;
                for value in values {
                    tuple.serialize_field(value)?;
                }
                tuple.end()
            }
            Self::UnitVariant(variant) => serializer.serialize_unit_variant("Kind", 0, variant),
            Self::NewtypeVariant(variant, value) => {
                serializer.serialize_newtype_variant("Kind", 0, variant, value)
            }
            Self::TupleVariant(variant, values) => {
                let mut tuple =
                    serializer.serialize_tuple_variant("Kind", 0, variant, values.len())?;
                for value in values {
                    tuple.serialize_field(value)?;
                }
                tuple.end()
            }
            Self::StructVariant(variant, fields) => {
                let mut object =
                    serializer.serialize_struct_variant("Kind", 0, variant, fields.len())?;
                for (name, value) in fields {
                    object.serialize_field(name, value)?;
                }
                object.end()
            }
            Self::Struct(fields) => {
                let mut object = serializer.serialize_struct("Record", fields.len())?;
                for (name, value) in fields {
                    object.serialize_field(name, value)?;
                }
                object.end()
            }
            Self::Map(entries) => {
                let mut map = serializer.serialize_map(Some(entries.len()))?;
                for (key, value) in entries {
                    map.serialize_entry(key, value)?;
                }
                map.end()
            }
        }
    }
}

fn name() -> impl Strategy<Value = &'static str> + Clone {
    proptest::sample::select(NAMES.to_vec())
}

/// Integers around the ends of the safe range, and ordinary ones.
fn signed() -> impl Strategy<Value = i64> {
    prop_oneof![
        -10_i64..10,
        9_007_199_254_740_989_i64..9_007_199_254_740_994,
        -9_007_199_254_740_994_i64..-9_007_199_254_740_989,
    ]
}

fn double() -> impl Strategy<Value = f64> {
    prop_oneof![
        any::<f64>(),
        proptest::sample::select(vec![
            0.0,
            -0.0,
            1.0,
            1e20,
            1e21,
            1e-7,
            f64::NAN,
            f64::INFINITY
        ]),
    ]
}

fn key() -> impl Strategy<Value = Key> {
    prop_oneof![
        8 => name().prop_map(Key::Text),
        2 => (0_u64..12).prop_map(Key::Unsigned),
        1 => (-3_i128..3).prop_map(Key::Signed),
        1 => proptest::sample::select(vec![1.0, -0.0, 1e21]).prop_map(Key::Float),
        1 => any::<bool>().prop_map(Key::Flag),
        1 => proptest::sample::select(vec!['a', '1', '\u{10000}']).prop_map(Key::Character),
    ]
}

fn leaf() -> impl Strategy<Value = Node> {
    prop_oneof![
        Just(Node::Unit),
        Just(Node::Absent),
        any::<bool>().prop_map(Node::Flag),
        any::<char>().prop_map(Node::Character),
        signed().prop_map(Node::Signed),
        signed().prop_map(|value| Node::Unsigned(value.unsigned_abs())),
        any::<i128>().prop_map(Node::Wide),
        any::<u128>().prop_map(Node::WideUnsigned),
        any::<f32>().prop_map(Node::Single),
        double().prop_map(Node::Double),
        ".*".prop_map(Node::Text),
        proptest::collection::vec(any::<u8>(), 0..4).prop_map(Node::Bytes),
        prop_oneof![
            any::<i64>().prop_map(serde_json::Number::from),
            any::<u64>().prop_map(serde_json::Number::from),
            proptest::sample::select(vec!["1.50e3", "-0", "123456789012345678901234567890"])
                .prop_map(|text| serde_json::from_str(text).unwrap()),
        ]
        .prop_map(Node::Number),
        name().prop_map(Node::UnitVariant),
    ]
}

fn node() -> impl Strategy<Value = Node> {
    leaf().prop_recursive(4, 48, 6, |inner| {
        let values = proptest::collection::vec(inner.clone(), 0..5);
        let fields = proptest::collection::vec((name(), inner.clone()), 0..7);
        prop_oneof![
            inner
                .clone()
                .prop_map(|value| Node::Present(Box::new(value))),
            inner
                .clone()
                .prop_map(|value| Node::Newtype(Box::new(value))),
            values.clone().prop_map(Node::Sequence),
            values.clone().prop_map(Node::Tuple),
            values.clone().prop_map(Node::TupleStruct),
            (name(), inner.clone())
                .prop_map(|(variant, value)| Node::NewtypeVariant(variant, Box::new(value))),
            (name(), values).prop_map(|(variant, values)| Node::TupleVariant(variant, values)),
            (name(), fields.clone())
                .prop_map(|(variant, fields)| Node::StructVariant(variant, fields)),
            fields.prop_map(Node::Struct),
            proptest::collection::vec((key(), inner), 0..7).prop_map(Node::Map),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn every_value_is_written_as_its_tree_would_be(value in node()) {
        match (from_a_tree(&value), encode_record(&value)) {
            (Ok(expected), Ok(written)) => {
                prop_assert_eq!(&written, &expected);
                let mut verification = Verification::new(&expected);
                write_canonical(&value, &mut verification).unwrap();
                prop_assert!(verification.matches());
            }
            (Err(_), Err(_)) => {}
            (expected, written) => prop_assert!(false, "tree {expected:?}, written {written:?}"),
        }
    }
}

#[test]
fn the_kind_of_a_refusal_is_the_one_of_the_fault() {
    assert!(matches!(
        encode_record(&Node::Double(f64::NAN)),
        Err(RecordError::Encode(_))
    ));
    assert_eq!(
        encode_record(&Node::Sequence(vec![Node::Double(f64::NAN)])).unwrap(),
        b"[null]"
    );
    assert!(matches!(
        encode_record(&Node::Struct(vec![("a", Node::Unsigned(u64::MAX))])),
        Err(RecordError::UnsafeInteger {
            negative: false,
            ..
        })
    ));
    assert!(matches!(
        encode_record(&Node::Struct(vec![
            ("a", Node::Flag(true)),
            ("a", Node::Double(f64::NAN)),
        ])),
        Err(RecordError::Encode(_))
    ));
    assert!(matches!(
        encode_record(&Node::Map(vec![(Key::Nothing, Node::Unit)])),
        Err(RecordError::Encode(_))
    ));
    let raw = serde_json::value::RawValue::from_string("1".to_owned()).unwrap();
    assert!(matches!(encode_record(&raw), Err(RecordError::Encode(_))));
}

#[test]
fn a_record_that_serializes_differently_a_second_time_is_refused() {
    struct Growing(Cell<usize>);
    impl Serialize for Growing {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let names = ["b", "a", "c"];
            self.0.set(self.0.get() + 1);
            let count = (self.0.get() + 1).min(names.len());
            let mut object = serializer.serialize_struct("Growing", count)?;
            for name in names.iter().take(count) {
                object.serialize_field(name, &true)?;
            }
            object.end()
        }
    }
    assert!(matches!(
        encode_record(&Growing(Cell::new(0))),
        Err(RecordError::ChangedWhileWritten)
    ));
}

#[test]
fn an_object_cannot_lend_its_member_names_to_another_object_on_the_next_visit() {
    struct Changing(Cell<bool>);
    impl Changing {
        fn name(&self) -> &'static str {
            if self.0.replace(true) {
                "later"
            } else {
                "first"
            }
        }
    }

    struct Map(Changing);
    impl Serialize for Map {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut object = serializer.serialize_map(Some(1))?;
            object.serialize_entry(self.0.name(), &true)?;
            object.end()
        }
    }

    struct Variant(Changing);
    impl Serialize for Variant {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut object = serializer.serialize_struct_variant("Choice", 0, self.0.name(), 1)?;
            object.serialize_field("key", &true)?;
            object.end()
        }
    }

    for result in [
        encode_record(&Map(Changing(Cell::new(false)))),
        encode_record(&Variant(Changing(Cell::new(false)))),
    ] {
        assert!(matches!(result, Err(RecordError::ChangedWhileWritten)));
    }
}

#[test]
fn a_difference_is_kept_and_a_later_refusal_still_reported() {
    let record = Node::Sequence(vec![Node::Flag(true), Node::Unsigned(u64::MAX)]);
    let mut verification = Verification::new(b"[false,1]");
    assert!(matches!(
        write_canonical(&record, &mut verification),
        Err(RecordError::UnsafeInteger { .. })
    ));
    assert!(!verification.matches());
    for other in [&b"[true ]"[..], b"[true]x", b"[true"] {
        let mut verification = Verification::new(other);
        write_canonical(&[true], &mut verification).unwrap();
        assert!(!verification.matches(), "{other:?}");
    }
}

/// An entry whose fields are declared out of canonical order, as the rows of a report are.
#[derive(Serialize)]
struct Row {
    source: u64,
    kind: &'static str,
    target: Option<u64>,
}

#[derive(Serialize)]
struct Table {
    rows: Vec<Row>,
    names: BTreeMap<u32, &'static str>,
}

#[test]
fn the_comparison_of_a_record_allocates_no_more_for_a_longer_one() {
    let peak = |rows: u64| {
        let record = Table {
            rows: (0..rows)
                .map(|source| Row {
                    source,
                    kind: "branch",
                    target: Some(source + 1),
                })
                .collect(),
            names: BTreeMap::new(),
        };
        let bytes = encode_record(&record).unwrap();
        assert_eq!(bytes, from_a_tree(&record).unwrap());
        let measured = allocation_counter::measure(|| {
            let mut verification = Verification::new(&bytes);
            write_canonical(&record, &mut verification).unwrap();
            assert!(verification.matches());
        });
        (measured.bytes_max, bytes.len())
    };
    let (short, _) = peak(10);
    let (long, length) = peak(10_000);
    assert_eq!(long, short, "{length} bytes were compared");
}

#[test]
fn the_private_number_shape_cannot_hide_an_extra_field_or_replace_the_value() {
    use super::struct_fields::SERDE_JSON_NUMBER;

    #[derive(Debug, Clone, Copy)]
    enum Fields {
        Extra,
        Duplicate,
        Misnamed,
        Missing,
        Integer,
        WrongLength,
    }

    impl Serialize for Fields {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let count = if matches!(self, Self::WrongLength) {
                2
            } else {
                1
            };
            let mut fields = serializer.serialize_struct(SERDE_JSON_NUMBER, count)?;
            match self {
                Self::Extra => {
                    fields.serialize_field(SERDE_JSON_NUMBER, "1")?;
                    fields.serialize_field("extra", &u64::MAX)?;
                }
                Self::Duplicate => {
                    fields.serialize_field(SERDE_JSON_NUMBER, "1")?;
                    fields.serialize_field(SERDE_JSON_NUMBER, "2")?;
                }
                Self::Misnamed => fields.serialize_field("value", "1")?,
                Self::Integer => fields.serialize_field(SERDE_JSON_NUMBER, &1_u8)?,
                Self::Missing => {}
                Self::WrongLength => fields.serialize_field(SERDE_JSON_NUMBER, "1")?,
            }
            fields.end()
        }
    }

    for fields in [
        Fields::Extra,
        Fields::Duplicate,
        Fields::Misnamed,
        Fields::Missing,
        Fields::Integer,
        Fields::WrongLength,
    ] {
        assert!(
            matches!(encode_record(&fields), Err(RecordError::Encode(_))),
            "{fields:?}"
        );
    }
    let valid = serde_json::from_str::<serde_json::Number>("12.5").unwrap();
    assert_eq!(encode_record(&valid).unwrap(), b"12.5");
}

#[test]
fn an_unsafe_integer_inside_a_generic_value_is_refused_and_not_rounded() {
    for text in [
        "9007199254740993",
        "-9007199254740993",
        "18446744073709551615",
        "123456789012345678901234567890",
        "1234567890123456789012345678901234567890123",
    ] {
        let value: serde_json::Value =
            serde_json::from_str(&format!(r#"{{"a":[{text}]}}"#)).unwrap();

        let written = encode_record(&value);

        assert!(written.is_err(), "{text}: {written:?}");
    }
    let safe: serde_json::Value =
        serde_json::from_str(r"[9007199254740991,-9007199254740991,1e30,-0]").unwrap();
    assert_eq!(
        encode_record(&safe).unwrap(),
        br"[9007199254740991,-9007199254740991,1e+30,0]"
    );
}
