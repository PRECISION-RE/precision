use buffa_descriptor::reflect::{DynamicMessage, Value};
use buffa_descriptor::{DescriptorPool, FieldDescriptor, FieldKind, SingularKind};

use super::constants::FIELD_GROUP;
use super::rule_entry::RuleEntry;
use super::rule_scope::RuleScope;
use super::rule_value::RuleValue;
use crate::descriptor::{DescriptorError, DescriptorModel, OptionReader};

use super::constants::{
    FIELD_RULES_EXTENSION, ITEMS_RULE, KEYS_RULE, MAP_GROUP, REPEATED_GROUP, VALUES_RULE,
};

impl DescriptorModel {
    /// The validation rules set on `field` with the `buf.validate.field` option, flattened in the order the
    /// validation file declares them;
    /// the rules of the elements of a repeated field and of the keys and values of a map field come with the scope
    /// they apply in. A field with no rule gives none.
    ///
    /// `element` names the field in an error.
    ///
    /// # Errors
    ///
    /// [`DescriptorError::OptionsUndecodable`] when the options of the field cannot be decoded.
    pub fn field_rules(
        &self,
        field: &FieldDescriptor,
        element: &str,
    ) -> Result<Vec<RuleEntry>, DescriptorError> {
        let Some(options) = field.options() else {
            return Ok(Vec::new());
        };
        let Some(rules) =
            OptionReader::extension_of(self.pool(), options, FIELD_RULES_EXTENSION, element)?
        else {
            return Ok(Vec::new());
        };
        let mut entries = Vec::new();
        collect_field_rules(&rules, RuleScope::Field, &mut entries);
        Ok(entries)
    }
}

/// Collects the rules of a `FieldRules` message: its own, and those of the family it holds.
fn collect_field_rules(rules: &DynamicMessage, scope: RuleScope, out: &mut Vec<RuleEntry>) {
    let pool = rules.pool();
    for field in pool.message(rules.message_index()).fields() {
        match rules.field_by_number(field.number()) {
            Some(Value::Message(family)) => {
                collect_family(family, field.name(), scope, out);
            }
            Some(value) => out.push(
                RuleEntry::builder()
                    .scope(scope)
                    .group(FIELD_GROUP.to_owned())
                    .rule(field.name().to_owned())
                    .value(rule_value(pool, field, value))
                    .build(),
            ),
            None => {}
        }
    }
}

/// Collects the rules of one family message, descending into the rules of elements, keys and values.
fn collect_family(rules: &DynamicMessage, group: &str, scope: RuleScope, out: &mut Vec<RuleEntry>) {
    let pool = rules.pool();
    for field in pool.message(rules.message_index()).fields() {
        let Some(value) = rules.field_by_number(field.number()) else {
            continue;
        };
        let nested_scope = match (group, field.name()) {
            (REPEATED_GROUP, ITEMS_RULE) => Some(RuleScope::Items),
            (MAP_GROUP, KEYS_RULE) => Some(RuleScope::MapKeys),
            (MAP_GROUP, VALUES_RULE) => Some(RuleScope::MapValues),
            _ => None,
        };
        match (nested_scope, value) {
            (Some(nested), Value::Message(inner)) => collect_field_rules(inner, nested, out),
            _ => out.push(
                RuleEntry::builder()
                    .scope(scope)
                    .group(group.to_owned())
                    .rule(field.name().to_owned())
                    .value(rule_value(pool, field, value))
                    .build(),
            ),
        }
    }
}

/// The value of a rule as the model carries it.
fn rule_value(pool: &DescriptorPool, field: &FieldDescriptor, value: &Value) -> RuleValue {
    match value {
        Value::Bool(flag) => RuleValue::Bool(*flag),
        Value::I32(number) => RuleValue::Signed(i64::from(*number)),
        Value::I64(number) => RuleValue::Signed(*number),
        Value::U32(number) => RuleValue::Unsigned(u64::from(*number)),
        Value::U64(number) => RuleValue::Unsigned(*number),
        Value::F32(number) => RuleValue::Float(f64::from(*number)),
        Value::F64(number) => RuleValue::Float(*number),
        Value::String(text) => RuleValue::Text(text.clone()),
        Value::Bytes(bytes) => RuleValue::Bytes(bytes.clone()),
        Value::EnumNumber(number) => enum_value(pool, field, *number),
        Value::List(items) => RuleValue::List(
            items
                .iter()
                .map(|item| rule_value(pool, field, item))
                .collect(),
        ),
        Value::Message(_) | Value::Map(_) => RuleValue::Opaque,
    }
}

/// The name of the enum value `number` of `field`, or the number itself when the enum does not define it.
fn enum_value(pool: &DescriptorPool, field: &FieldDescriptor, number: i32) -> RuleValue {
    let kind = match field.kind() {
        FieldKind::Singular(kind) | FieldKind::List(kind) => Some(kind),
        FieldKind::Map { .. } => None,
    };
    match kind {
        Some(SingularKind::Enum(index)) => pool
            .enumeration(index)
            .value(number)
            .map_or(RuleValue::Signed(i64::from(number)), |value| {
                RuleValue::EnumName(value.name().to_owned())
            }),
        _ => RuleValue::Signed(i64::from(number)),
    }
}
