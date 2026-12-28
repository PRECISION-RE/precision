//! Arbitrary instances of any message of a contract, built from its descriptors alone.
//!
//! The instances satisfy the rules of the contract that the JSON Schema expresses, so the `ProtoJSON` of an instance
//! is a value the schema must accept. A rule this generator does not know how to satisfy stops it with a message
//! naming the rule, so a new rule is never left out unnoticed.

use std::sync::Arc;

use buffa::editions::FieldPresence;
use buffa_descriptor::reflect::{DynamicMessage, MapKey, MapValue, ReflectMessageMut, Value};
use buffa_descriptor::{
    DescriptorPool, FieldDescriptor, FieldKind, MessageIndex, ScalarType, SingularKind,
};
use precision_contract_projection::{
    DescriptorModel, RuleCatalog, RuleEntry, RuleScope, RuleStatus, RuleValue,
};

/// Optional messages nested deeper than this are left out.
const MAX_DEPTH: u32 = 3;

/// Largest number of elements the generator gives a list or a map unless a rule bounds it.
const MAX_ELEMENTS: u64 = 3;

/// Largest length of a string or of bytes the generator gives unless a rule bounds it.
const MAX_LENGTH: u64 = 12;

/// Characters strings are made of: ASCII, a two-byte letter, a three-byte letter and a character outside the basic
/// plane, which UTF-16 spells with two code units.
const ALPHABET: [char; 8] = ['a', 'Z', '7', '_', '\u{e9}', '\u{65e5}', '\u{1F600}', ' '];

/// Number of distinct finite floating-point values the generator draws, in thousandths.
const FLOAT_STEPS: u64 = 60_000;

/// Offset that centres the finite floating-point values on zero, in whole units.
const FLOAT_OFFSET: f64 = 30.0;

/// Thousandths in one unit.
const FLOAT_SCALE: f64 = 1000.0;

/// A small deterministic generator of numbers, seeded by the test.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// A number in `low..=high`.
    fn between(&mut self, low: u64, high: u64) -> u64 {
        low + self.next() % (high - low + 1)
    }

    /// A position in `0..length`.
    fn index_below(&mut self, length: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(length).unwrap()).unwrap()
    }

    fn chance(&mut self) -> bool {
        self.next().is_multiple_of(2)
    }
}

/// Bounds on the size of the values of one scope of a field.
#[derive(Clone, Copy)]
struct Bounds {
    low: u64,
    high: u64,
}

/// An arbitrary instance of the message `full_name`, derived from `seed`.
pub(crate) fn arbitrary_message(
    model: &DescriptorModel,
    full_name: &str,
    seed: u64,
) -> DynamicMessage {
    let pool = Arc::clone(model.pool());
    let index = pool.message_index(full_name).unwrap();
    let mut generator = Generator {
        model,
        pool,
        random: Random(seed),
    };
    generator.message(index, 0)
}

struct Generator<'a> {
    model: &'a DescriptorModel,
    pool: Arc<DescriptorPool>,
    random: Random,
}

impl Generator<'_> {
    fn message(&mut self, index: MessageIndex, depth: u32) -> DynamicMessage {
        let pool = Arc::clone(&self.pool);
        let descriptor = pool.message(index);
        let mut message = DynamicMessage::new(Arc::clone(&pool), index);
        // For each oneof, the field index of the member that is set, none for no member.
        let chosen: Vec<Option<u16>> = descriptor
            .oneofs()
            .iter()
            .map(|oneof| {
                let members = oneof.field_indices();
                if oneof.is_synthetic() || members.is_empty() || self.random.chance() {
                    None
                } else {
                    Some(members[self.random.index_below(members.len())])
                }
            })
            .collect();
        for (position, field) in descriptor.fields().iter().enumerate() {
            if let Some(oneof) = field.oneof_index().map(usize::from) {
                let synthetic = descriptor.oneofs()[oneof].is_synthetic();
                if !synthetic && chosen[oneof] != Some(u16::try_from(position).unwrap()) {
                    continue;
                }
            }
            let element = format!("{}.{}", descriptor.full_name(), field.name());
            let rules = self.model.field_rules(field, &element).unwrap();
            if let Some(value) = self.field_value(field, &rules, depth) {
                message.set(field, value);
            }
        }
        message
    }

    fn field_value(
        &mut self,
        field: &FieldDescriptor,
        rules: &[RuleEntry],
        depth: u32,
    ) -> Option<Value> {
        check_rules_are_known(field, rules);
        match field.kind() {
            FieldKind::Singular(kind) => {
                if field.presence() == FieldPresence::Explicit && !self.random.chance() {
                    return None;
                }
                self.singular(kind, rules, RuleScope::Field, depth)
            }
            FieldKind::List(kind) => {
                let bounds = size_bounds(rules, "min_items", "max_items");
                let count = self.random.between(bounds.low, bounds.high);
                let items: Vec<Value> = (0..count)
                    .filter_map(|_| self.singular(kind, rules, RuleScope::Items, depth))
                    .collect();
                (!items.is_empty() || bounds.low == 0).then_some(Value::List(items))
            }
            FieldKind::Map { key, value } => {
                let bounds = size_bounds(rules, "min_pairs", "max_pairs");
                let count = self.random.between(bounds.low, bounds.high);
                let mut entries = Vec::new();
                for _ in 0..count {
                    let key = self.map_key(key, rules);
                    if let Some(value) = self.singular(value, rules, RuleScope::MapValues, depth) {
                        entries.push((key, value));
                    }
                }
                Some(Value::Map(MapValue::from_entries(entries)))
            }
        }
    }

    fn singular(
        &mut self,
        kind: SingularKind,
        rules: &[RuleEntry],
        scope: RuleScope,
        depth: u32,
    ) -> Option<Value> {
        match kind {
            SingularKind::Scalar(scalar) => Some(self.scalar(scalar, rules, scope)),
            SingularKind::Enum(index) => {
                let values = self.pool.enumeration(index).values();
                Some(Value::EnumNumber(
                    values[self.random.index_below(values.len())].number(),
                ))
            }
            SingularKind::Message(index) => {
                let minimum = match scope {
                    RuleScope::Items => size_bounds(rules, "min_items", "max_items").low,
                    RuleScope::MapValues => size_bounds(rules, "min_pairs", "max_pairs").low,
                    RuleScope::Field | RuleScope::MapKeys => 0,
                };
                (minimum > 0 || depth < MAX_DEPTH)
                    .then(|| Value::Message(self.message(index, depth + 1)))
            }
        }
    }

    fn scalar(&mut self, scalar: ScalarType, rules: &[RuleEntry], scope: RuleScope) -> Value {
        match scalar {
            ScalarType::String => Value::String(self.text(rules, scope)),
            ScalarType::Bytes => {
                let bounds = length_bounds(rules, scope, "bytes");
                let length = self.random.between(bounds.low, bounds.high);
                Value::Bytes(
                    (0..length)
                        .map(|_| self.random.next().to_le_bytes()[0])
                        .collect(),
                )
            }
            ScalarType::Bool => Value::Bool(self.boolean(rules, scope)),
            ScalarType::Double => Value::F64(self.double()),
            ScalarType::Float => Value::F32(self.single()),
            ScalarType::Int32 | ScalarType::Sint32 | ScalarType::Sfixed32 => {
                Value::I32(self.signed_32(rules, scope))
            }
            ScalarType::Int64 | ScalarType::Sint64 | ScalarType::Sfixed64 => {
                Value::I64(self.signed_64())
            }
            ScalarType::Uint32 | ScalarType::Fixed32 => Value::U32(self.unsigned_32(rules, scope)),
            ScalarType::Uint64 | ScalarType::Fixed64 => Value::U64(self.unsigned_64()),
        }
    }

    fn map_key(&mut self, key: ScalarType, rules: &[RuleEntry]) -> MapKey {
        match key {
            ScalarType::String => MapKey::String(self.text(rules, RuleScope::MapKeys)),
            ScalarType::Bool => MapKey::Bool(self.boolean(rules, RuleScope::MapKeys)),
            ScalarType::Int32 | ScalarType::Sint32 | ScalarType::Sfixed32 => {
                MapKey::I32(self.signed_32(&[], RuleScope::MapKeys))
            }
            ScalarType::Int64 | ScalarType::Sint64 | ScalarType::Sfixed64 => {
                MapKey::I64(self.signed_64())
            }
            ScalarType::Uint32 | ScalarType::Fixed32 => {
                MapKey::U32(self.unsigned_32(rules, RuleScope::MapKeys))
            }
            ScalarType::Uint64 | ScalarType::Fixed64 => MapKey::U64(self.unsigned_64()),
            ScalarType::Double | ScalarType::Float | ScalarType::Bytes => {
                panic!("{key:?} is no key of a map")
            }
        }
    }

    fn boolean(&mut self, rules: &[RuleEntry], scope: RuleScope) -> bool {
        rules
            .iter()
            .find_map(|entry| {
                if entry.scope() == scope
                    && entry.group() == "bool"
                    && entry.rule() == "const"
                    && let RuleValue::Bool(value) = entry.value()
                {
                    return Some(*value);
                }
                None
            })
            .unwrap_or_else(|| self.random.chance())
    }

    fn text(&mut self, rules: &[RuleEntry], scope: RuleScope) -> String {
        let bounds = length_bounds(rules, scope, "string");
        if let Some(RuleValue::List(choices)) = rules
            .iter()
            .find(|entry| {
                entry.scope() == scope && entry.group() == "string" && entry.rule() == "in"
            })
            .map(RuleEntry::value)
        {
            let choices: Vec<_> = choices
                .iter()
                .filter_map(RuleValue::as_text)
                .filter(|value| {
                    let length = value.chars().count() as u64;
                    rules
                        .iter()
                        .filter(|entry| entry.scope() == scope && entry.group() == "string")
                        .all(|entry| match (entry.rule(), entry.value().as_unsigned()) {
                            ("min_len", Some(minimum)) => length >= minimum,
                            ("max_len", Some(maximum)) => length <= maximum,
                            ("len", Some(exact)) => length == exact,
                            _ => true,
                        })
                })
                .collect();
            assert_ne!(
                choices,
                [] as [&str; 0],
                "no allowed string satisfies the declared length bounds"
            );
            return choices[self.random.index_below(choices.len())].to_owned();
        }
        let length = self.random.between(bounds.low, bounds.high);
        (0..length)
            .map(|_| ALPHABET[self.random.index_below(ALPHABET.len())])
            .collect()
    }

    /// Half the time a corner of the range, the other half any value.
    fn corner_or_any(&mut self, corners: &[u64]) -> u64 {
        if self.random.chance() {
            corners[self.random.index_below(corners.len())]
        } else {
            self.random.next()
        }
    }

    fn signed_32(&mut self, rules: &[RuleEntry], scope: RuleScope) -> i32 {
        let corners = [0, 1, u64::MAX, i32::MAX.unsigned_abs().into(), 0x8000_0000];
        // Truncating to 32 bits keeps the corners and spreads the rest.
        let value = i32::from_ne_bytes(
            self.corner_or_any(&corners).to_le_bytes()[..4]
                .try_into()
                .unwrap(),
        );
        let minimum = rules
            .iter()
            .filter(|entry| {
                entry.scope() == scope && entry.group() == "int32" && entry.rule() == "gte"
            })
            .filter_map(|entry| match entry.value() {
                RuleValue::Signed(value) => Some(*value),
                RuleValue::Unsigned(value) => i64::try_from(*value).ok(),
                _ => None,
            })
            .max()
            .unwrap_or(i64::from(i32::MIN));
        let maximum = rules
            .iter()
            .filter(|entry| {
                entry.scope() == scope && entry.group() == "int32" && entry.rule() == "lte"
            })
            .filter_map(|entry| match entry.value() {
                RuleValue::Signed(value) => Some(*value),
                RuleValue::Unsigned(value) => i64::try_from(*value).ok(),
                _ => None,
            })
            .min()
            .unwrap_or(i64::from(i32::MAX));
        assert!(
            minimum <= maximum,
            "int32 constraints have no admissible value"
        );
        value.clamp(
            i32::try_from(minimum).unwrap(),
            i32::try_from(maximum).unwrap(),
        )
    }

    fn signed_64(&mut self) -> i64 {
        let corners = [0, 1, u64::MAX, i64::MAX.unsigned_abs(), 1 << 63];
        i64::from_ne_bytes(self.corner_or_any(&corners).to_le_bytes())
    }

    fn unsigned_32(&mut self, rules: &[RuleEntry], scope: RuleScope) -> u32 {
        let corners = [
            0,
            1,
            u64::from(u32::MAX),
            u64::from(i32::MAX.unsigned_abs()),
        ];
        let value = u32::from_le_bytes(
            self.corner_or_any(&corners).to_le_bytes()[..4]
                .try_into()
                .unwrap(),
        );
        let minimum = rules
            .iter()
            .filter(|entry| {
                entry.scope() == scope && entry.group() == "uint32" && entry.rule() == "gte"
            })
            .filter_map(|entry| entry.value().as_unsigned())
            .max()
            .unwrap_or_default();
        let maximum = rules
            .iter()
            .filter(|entry| {
                entry.scope() == scope && entry.group() == "uint32" && entry.rule() == "lte"
            })
            .filter_map(|entry| entry.value().as_unsigned())
            .min()
            .unwrap_or(u64::from(u32::MAX));
        assert!(
            minimum <= maximum,
            "uint32 constraints have no admissible value"
        );
        value.clamp(
            u32::try_from(minimum).unwrap(),
            u32::try_from(maximum).unwrap(),
        )
    }

    fn unsigned_64(&mut self) -> u64 {
        let corners = [0, 1, u64::MAX, i64::MAX.unsigned_abs(), 1 << 63];
        self.corner_or_any(&corners)
    }

    fn double(&mut self) -> f64 {
        match self.random.between(0, 5) {
            0 => f64::NAN,
            1 => f64::INFINITY,
            2 => f64::NEG_INFINITY,
            _ => self.finite() - FLOAT_OFFSET,
        }
    }

    fn single(&mut self) -> f32 {
        match self.random.between(0, 5) {
            0 => f32::NAN,
            1 => f32::INFINITY,
            2 => f32::NEG_INFINITY,
            _ => {
                let steps = u16::try_from(self.random.next() % FLOAT_STEPS).unwrap();
                f32::from(steps) / 1000.0 - 30.0
            }
        }
    }

    fn finite(&mut self) -> f64 {
        let steps = u32::try_from(self.random.next() % FLOAT_STEPS).unwrap();
        f64::from(steps) / FLOAT_SCALE
    }
}

/// Stops with the name of any exact rule the generator does not know how to satisfy.
fn check_rules_are_known(field: &FieldDescriptor, rules: &[RuleEntry]) {
    for entry in rules {
        let handled = matches!(
            (entry.group(), entry.rule()),
            ("string", "min_len" | "max_len" | "len" | "in")
                | ("bool", "const")
                | ("int32" | "uint32", "gte" | "lte")
                | ("enum", "defined_only")
                | ("bytes", _)
                | ("repeated", "min_items" | "max_items")
                | ("map", "min_pairs" | "max_pairs")
        );
        let exact = RuleCatalog::status_of(entry.group(), entry.rule()) == Some(RuleStatus::Exact);
        assert!(
            handled || !exact || entry.rule() == "example",
            "the arbitrary instances do not satisfy the exact rule {} of the field {}",
            entry.qualified_name(),
            field.name()
        );
    }
}

/// The bounds on the length of the strings or bytes of `scope`, the rules of the family `group` applied.
fn length_bounds(rules: &[RuleEntry], scope: RuleScope, group: &str) -> Bounds {
    let mut bounds = Bounds {
        low: 0,
        high: MAX_LENGTH,
    };
    for entry in rules
        .iter()
        .filter(|entry| entry.scope() == scope && entry.group() == group)
    {
        let Some(limit) = entry.value().as_unsigned() else {
            continue;
        };
        match entry.rule() {
            "min_len" => bounds.low = limit,
            "max_len" => bounds.high = limit,
            "len" => {
                bounds.low = limit;
                bounds.high = limit;
            }
            _ => {}
        }
    }
    bounds.high = bounds.high.min(bounds.low.max(MAX_LENGTH)).max(bounds.low);
    bounds
}

/// The bounds on the number of elements of a list or a map from its rules.
fn size_bounds(rules: &[RuleEntry], minimum: &str, maximum: &str) -> Bounds {
    let mut bounds = Bounds {
        low: 0,
        high: MAX_ELEMENTS,
    };
    for entry in rules
        .iter()
        .filter(|entry| entry.scope() == RuleScope::Field)
    {
        let Some(limit) = entry.value().as_unsigned() else {
            continue;
        };
        if entry.rule() == minimum {
            bounds.low = limit;
        } else if entry.rule() == maximum {
            bounds.high = limit;
        }
    }
    bounds.high = bounds.high.max(bounds.low);
    bounds
}
