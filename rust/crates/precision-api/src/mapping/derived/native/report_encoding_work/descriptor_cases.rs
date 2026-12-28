use buffa_descriptor::{DescriptorPool, FieldKind, MessageDescriptor, ScalarType, SingularKind};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

pub(super) fn report_cases() -> (Vec<Value>, BTreeSet<String>) {
    let pool = DescriptorPool::decode(precision_contract::DESCRIPTOR_SET).unwrap();
    let report = pool
        .message_by_name("precision.analysis.v1.AnalyzeStaticResponse")
        .unwrap();
    let cases = message_cases(&pool, report, &mut BTreeSet::new());
    let mut expected = BTreeSet::new();
    expected_coverage(&pool, report, &mut BTreeSet::new(), &mut expected);
    let mut observed = BTreeSet::new();
    for case in &cases {
        observe_coverage(&pool, report, case, &mut observed);
    }
    assert_eq!(observed, expected);
    (cases, observed)
}

fn message_cases(
    pool: &DescriptorPool,
    message: &MessageDescriptor,
    ancestors: &mut BTreeSet<String>,
) -> Vec<Value> {
    assert!(
        ancestors.insert(message.full_name().to_owned()),
        "recursive report message {}",
        message.full_name()
    );
    let mut baseline = Map::new();
    let mut alternatives = Vec::new();
    for field in message.fields() {
        let (kind, repeated) = match field.kind() {
            FieldKind::Singular(kind) => (kind, false),
            FieldKind::List(kind) => (kind, true),
            FieldKind::Map { .. } => panic!("report map field {}", field.name()),
        };
        let siblings = field.oneof_index().map_or_default(|index| {
            message.oneofs()[usize::from(index)]
                .field_indices()
                .iter()
                .map(|index| message.fields()[usize::from(*index)].json_name().to_owned())
                .collect::<Vec<_>>()
        });
        let mut variants = singular_cases(pool, kind, ancestors)
            .into_iter()
            .map(|value| {
                if repeated {
                    Value::Array(vec![value.clone(), value])
                } else {
                    value
                }
            })
            .collect::<Vec<_>>();
        if repeated {
            variants.push(Value::Array(Vec::new()));
        }
        let baseline_occupied = siblings.iter().any(|key| baseline.contains_key(key));
        if !baseline_occupied {
            baseline.insert(field.json_name().to_owned(), variants[0].clone());
        }
        for value in variants.into_iter().skip(usize::from(!baseline_occupied)) {
            alternatives.push((field.json_name().to_owned(), value, siblings.clone()));
        }
        alternatives.push((field.json_name().to_owned(), Value::Null, siblings));
    }
    ancestors.remove(message.full_name());
    let mut cases = vec![Value::Object(baseline.clone()), Value::Object(Map::new())];
    for (key, value, siblings) in alternatives {
        let mut fields = baseline.clone();
        for sibling in siblings {
            fields.remove(&sibling);
        }
        if value.is_null() {
            fields.remove(&key);
        } else {
            fields.insert(key, value);
        }
        cases.push(Value::Object(fields));
    }
    cases
}

fn expected_coverage(
    pool: &DescriptorPool,
    message: &MessageDescriptor,
    visited: &mut BTreeSet<String>,
    expected: &mut BTreeSet<String>,
) {
    if !visited.insert(message.full_name().to_owned()) {
        return;
    }
    expected.insert(format!("{}:empty", message.full_name()));
    expected.insert(format!("{}:populated", message.full_name()));
    for field in message.fields() {
        let prefix = format!("{}.{}", message.full_name(), field.name());
        expected.insert(format!("{prefix}:present"));
        expected.insert(format!("{prefix}:absent"));
        let kind = match field.kind() {
            FieldKind::Singular(kind) => kind,
            FieldKind::List(kind) => {
                expected.insert(format!("{prefix}:empty-list"));
                kind
            }
            FieldKind::Map { .. } => panic!("report map field {}", field.name()),
        };
        match kind {
            SingularKind::Message(index) => {
                expected_coverage(pool, pool.message(index), visited, expected);
            }
            SingularKind::Scalar(ScalarType::Uint64 | ScalarType::Fixed64) => {
                expected.insert(format!("{prefix}:zero"));
                expected.insert(format!("{prefix}:maximum"));
            }
            _ => {}
        }
    }
}

fn observe_coverage(
    pool: &DescriptorPool,
    message: &MessageDescriptor,
    value: &Value,
    observed: &mut BTreeSet<String>,
) {
    let fields = value.as_object().unwrap();
    observed.insert(format!(
        "{}:{}",
        message.full_name(),
        if fields.is_empty() {
            "empty"
        } else {
            "populated"
        }
    ));
    for field in message.fields() {
        let prefix = format!("{}.{}", message.full_name(), field.name());
        let Some(value) = fields.get(field.json_name()) else {
            observed.insert(format!("{prefix}:absent"));
            continue;
        };
        observed.insert(format!("{prefix}:present"));
        let (kind, values) = match field.kind() {
            FieldKind::Singular(kind) => (kind, std::slice::from_ref(value)),
            FieldKind::List(kind) => {
                let values = value.as_array().unwrap();
                if values.is_empty() {
                    observed.insert(format!("{prefix}:empty-list"));
                }
                (kind, values.as_slice())
            }
            FieldKind::Map { .. } => panic!("report map field {}", field.name()),
        };
        for value in values {
            match kind {
                SingularKind::Message(index) => {
                    observe_coverage(pool, pool.message(index), value, observed);
                }
                SingularKind::Scalar(ScalarType::Uint64 | ScalarType::Fixed64) => {
                    observed.insert(format!(
                        "{prefix}:{}",
                        if value.as_str().unwrap() == "0" {
                            "zero"
                        } else {
                            "maximum"
                        }
                    ));
                }
                _ => {}
            }
        }
    }
}

fn singular_cases(
    pool: &DescriptorPool,
    kind: SingularKind,
    ancestors: &mut BTreeSet<String>,
) -> Vec<Value> {
    match kind {
        SingularKind::Message(index) => message_cases(pool, pool.message(index), ancestors),
        SingularKind::Enum(index) => vec![Value::String(
            pool.enumeration(index)
                .values()
                .last()
                .unwrap()
                .name()
                .to_owned(),
        )],
        SingularKind::Scalar(scalar) => match scalar {
            ScalarType::Uint64 | ScalarType::Fixed64 => vec![
                Value::String(u64::MAX.to_string()),
                Value::String("0".to_owned()),
            ],
            ScalarType::Int64 | ScalarType::Sfixed64 | ScalarType::Sint64 => vec![
                Value::String(i64::MIN.to_string()),
                Value::String("0".to_owned()),
            ],
            ScalarType::Uint32 | ScalarType::Fixed32 => vec![Value::from(u32::MAX), Value::from(0)],
            ScalarType::Int32 | ScalarType::Sfixed32 | ScalarType::Sint32 => {
                vec![Value::from(i32::MIN), Value::from(0)]
            }
            ScalarType::Bool => vec![Value::Bool(true), Value::Bool(false)],
            ScalarType::String => vec![
                Value::String("é\"\\\n".to_owned()),
                Value::String(String::new()),
            ],
            ScalarType::Bytes => vec![
                Value::String("AP8=".to_owned()),
                Value::String(String::new()),
            ],
            ScalarType::Float | ScalarType::Double => vec![Value::from(1), Value::from(0)],
        },
    }
}
