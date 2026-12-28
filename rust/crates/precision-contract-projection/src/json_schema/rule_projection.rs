use std::cmp::Ordering;

use serde_json::{Map, Number, Value};

use super::constants::{BASE64_CHARACTERS_PER_GROUP, BYTES_PER_BASE64_GROUP};
use crate::rules::{RuleCatalog, RuleEntry, RuleScope, RuleStatus, RuleValue};

/// How validation rules reach a JSON Schema.
#[derive(Debug, Clone, Copy)]
pub struct RuleProjection;

impl RuleProjection {
    /// The keywords an exact rule adds to the schema of the value it applies to, `None` when the rule is not
    /// exact or its value cannot be written as JSON.
    ///
    /// A rule that gives examples adds them under `examples`.
    #[must_use]
    pub fn exact_keywords(entry: &RuleEntry) -> Option<Map<String, Value>> {
        if RuleCatalog::status_of(entry.group(), entry.rule()) != Some(RuleStatus::Exact) {
            return None;
        }
        let wide = RuleCatalog::is_wide_numeric(entry.group());
        let value = entry.value();
        let mut keywords = Map::new();
        match entry.rule() {
            "min_len" => insert(&mut keywords, "minLength", unsigned_number(value)?),
            "max_len" => insert(&mut keywords, "maxLength", unsigned_number(value)?),
            "len" => {
                insert(&mut keywords, "minLength", unsigned_number(value)?);
                insert(&mut keywords, "maxLength", unsigned_number(value)?);
            }
            "min_items" => insert(&mut keywords, "minItems", unsigned_number(value)?),
            "max_items" => insert(&mut keywords, "maxItems", unsigned_number(value)?),
            "min_pairs" => insert(&mut keywords, "minProperties", unsigned_number(value)?),
            "max_pairs" => insert(&mut keywords, "maxProperties", unsigned_number(value)?),
            "lt" => insert(&mut keywords, "exclusiveMaximum", number(value)?),
            "lte" => insert(&mut keywords, "maximum", number(value)?),
            "gt" => insert(&mut keywords, "exclusiveMinimum", number(value)?),
            "gte" => insert(&mut keywords, "minimum", number(value)?),
            "const" => insert(&mut keywords, "const", scalar(value, wide)?),
            "in" => insert(&mut keywords, "enum", list(value, wide)?),
            "example" => insert(&mut keywords, "examples", list(value, wide)?),
            "defined_only" => {}
            _ => return None,
        }
        Some(keywords)
    }

    /// Whether the default value of a field breaks the exact rule `entry`, so that a field left out of the request,
    /// which stands for its default, is refused.
    ///
    /// Only a rule on the field as a whole counts, and only an exact one: the others are not in the schema.
    #[must_use]
    pub fn default_value_violates(entry: &RuleEntry) -> bool {
        if entry.scope() != RuleScope::Field
            || RuleCatalog::status_of(entry.group(), entry.rule()) != Some(RuleStatus::Exact)
        {
            return false;
        }
        let value = entry.value();
        let zero = RuleValue::Unsigned(0);
        match (entry.group(), entry.rule()) {
            ("string", "min_len" | "len") | ("repeated", "min_items") | ("map", "min_pairs") => {
                value.as_unsigned().is_some_and(|bound| bound > 0)
            }
            ("string", "const") => value.as_text().is_some_and(|text| !text.is_empty()),
            ("string", "in") => matches!(
                value,
                RuleValue::List(items) if !items.contains(&RuleValue::Text(String::new()))
            ),
            ("bool", "const") => *value == RuleValue::Bool(true),
            (_, "gt") => zero.compare_number(value) != Some(Ordering::Greater),
            (_, "gte") => zero.compare_number(value) == Some(Ordering::Less),
            (_, "lt") => zero.compare_number(value) != Some(Ordering::Less),
            (_, "lte") => zero.compare_number(value) == Some(Ordering::Greater),
            _ => false,
        }
    }

    /// A line that describes a rule the server enforces and the schema does not express.
    #[must_use]
    pub fn server_note(entry: &RuleEntry) -> String {
        let rule = format!("{} = {}", entry.qualified_name(), entry.value().describe());
        match entry.scope() {
            RuleScope::Field => rule,
            scope => format!("{scope}: {rule}"),
        }
    }

    /// The longest padded base64 text that can carry at most `bytes` bytes.
    #[must_use]
    pub const fn base64_length_bound(bytes: u64) -> u64 {
        bytes.div_ceil(BYTES_PER_BASE64_GROUP) * BASE64_CHARACTERS_PER_GROUP
    }
}

fn insert(keywords: &mut Map<String, Value>, keyword: &str, value: Value) {
    keywords.insert(keyword.to_owned(), value);
}

fn unsigned_number(value: &RuleValue) -> Option<Value> {
    value.as_unsigned().map(Value::from)
}

fn number(value: &RuleValue) -> Option<Value> {
    match value {
        RuleValue::Unsigned(number) => Some(Value::from(*number)),
        RuleValue::Signed(number) => Some(Value::from(*number)),
        RuleValue::Float(number) => Number::from_f64(*number).map(Value::Number),
        _ => None,
    }
}

/// A rule value as a JSON scalar; the numbers of 64-bit families as the decimal strings `ProtoJSON` writes.
fn scalar(value: &RuleValue, wide: bool) -> Option<Value> {
    match value {
        RuleValue::Bool(flag) => Some(Value::Bool(*flag)),
        RuleValue::Text(text) | RuleValue::EnumName(text) => Some(Value::String(text.clone())),
        RuleValue::Unsigned(number) if wide => Some(Value::String(number.to_string())),
        RuleValue::Signed(number) if wide => Some(Value::String(number.to_string())),
        RuleValue::Unsigned(_) | RuleValue::Signed(_) | RuleValue::Float(_) => number(value),
        _ => None,
    }
}

fn list(value: &RuleValue, wide: bool) -> Option<Value> {
    let RuleValue::List(items) = value else {
        return None;
    };
    items
        .iter()
        .map(|item| scalar(item, wide))
        .collect::<Option<Vec<Value>>>()
        .map(Value::Array)
}
