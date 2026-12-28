use buffa::editions::FieldPresence;
use buffa_descriptor::{
    FieldDescriptor, FieldKind, MessageDescriptor, MessageIndex, ScalarType, SingularKind,
};
use serde_json::{Map, Value, json};

use super::constants::{
    BOOLEAN_KEYS, DIALECT, EMPTY_MESSAGE, MAX_SIGNED_64_CHARACTERS, MAX_UNSIGNED_64_CHARACTERS,
    NON_FINITE_NUMBERS, SERVER_ENFORCED_KEYWORD, SIGNED_DECIMAL_PATTERN, TEXT_ORIGIN_KEYWORD,
    UNSIGNED_DECIMAL_PATTERN, WELL_KNOWN_PREFIX,
};
use super::error::SchemaError;
use super::rule_projection::RuleProjection;
use crate::descriptor::DescriptorModel;
use crate::rules::{RuleCatalog, RuleEntry, RuleScope, RuleStatus};

/// Builds the JSON Schema of one message with the definitions of the messages it reaches.
///
/// The schema publishes the form buffa writes `ProtoJSON` in: field names in lower camel case, 64-bit integers as
/// decimal strings, bytes as base64 text, enums by name, a oneof as sibling properties of which at most one is set.
pub(super) struct SchemaBuilder<'a> {
    model: &'a DescriptorModel,
    definitions: Map<String, Value>,
}

impl<'a> SchemaBuilder<'a> {
    /// The schema of the message `full_name`.
    pub(super) fn build(model: &'a DescriptorModel, full_name: &str) -> Result<Value, SchemaError> {
        let index =
            model
                .pool()
                .message_index(full_name)
                .ok_or_else(|| SchemaError::UnknownMessage {
                    name: full_name.to_owned(),
                })?;
        let mut builder = Self {
            model,
            definitions: Map::new(),
        };
        let mut root = builder.definition(index)?;
        root.insert("$schema".to_owned(), Value::String(DIALECT.to_owned()));
        if !builder.definitions.is_empty() {
            root.insert("$defs".to_owned(), Value::Object(builder.definitions));
        }
        Ok(Value::Object(root))
    }

    /// A reference to the definition of the message `index`, which is built on first use.
    fn reference(&mut self, index: MessageIndex) -> Result<Value, SchemaError> {
        let name = self.model.pool().message(index).full_name().to_owned();
        if !self.definitions.contains_key(&name) {
            // A placeholder first, so a message that reaches itself finds its own reference.
            self.definitions.insert(name.clone(), Value::Null);
            let definition = self.definition(index)?;
            self.definitions
                .insert(name.clone(), Value::Object(definition));
        }
        Ok(json!({ "$ref": format!("#/$defs/{name}") }))
    }

    fn definition(&mut self, index: MessageIndex) -> Result<Map<String, Value>, SchemaError> {
        let model = self.model;
        let message = model.pool().message(index);
        let name = message.full_name();
        if name.starts_with(WELL_KNOWN_PREFIX) {
            return well_known_definition(name);
        }
        let mut properties = Map::new();
        let mut required = Vec::new();
        let mut oneof_members: Vec<Vec<String>> = vec![Vec::new(); message.oneofs().len()];
        for field in message.fields() {
            let json_name = field.json_name().to_owned();
            let (schema, must_be_present) = self.field_schema(message, field)?;
            if must_be_present {
                required.push(Value::String(json_name.clone()));
            }
            if let Some(position) = field.oneof_index().map(usize::from) {
                let synthetic = message
                    .oneofs()
                    .get(position)
                    .is_some_and(buffa_descriptor::OneofDescriptor::is_synthetic);
                if !synthetic && let Some(members) = oneof_members.get_mut(position) {
                    members.push(json_name.clone());
                }
            }
            properties.insert(json_name, schema);
        }
        let mut definition = Map::new();
        definition.insert("type".to_owned(), json!("object"));
        definition.insert("properties".to_owned(), Value::Object(properties));
        definition.insert("additionalProperties".to_owned(), Value::Bool(false));
        if !required.is_empty() {
            definition.insert("required".to_owned(), Value::Array(required));
        }
        let exclusions = mutual_exclusions(&oneof_members);
        if !exclusions.is_empty() {
            definition.insert("not".to_owned(), json!({ "anyOf": exclusions }));
        }
        if let Some(text) = model.documentation(name) {
            definition.insert("description".to_owned(), Value::String(text.to_owned()));
        }
        Ok(definition)
    }

    fn field_schema(
        &mut self,
        message: &MessageDescriptor,
        field: &FieldDescriptor,
    ) -> Result<(Value, bool), SchemaError> {
        let element = format!("{}.{}", message.full_name(), field.name());
        let mut node = match field.kind() {
            FieldKind::Singular(kind) => self.singular(kind)?,
            FieldKind::List(kind) => json!({ "type": "array", "items": self.singular(kind)? }),
            FieldKind::Map { key, value } => json!({
                "type": "object",
                "propertyNames": key_schema(key),
                "additionalProperties": self.singular(value)?,
            }),
        };
        if let Some(origin) = self.model.text_origin(field, &element)?
            && origin.is_data()
            && let Some(values) = text_values(&mut node, field.kind())
        {
            values.insert(TEXT_ORIGIN_KEYWORD.to_owned(), json!(origin.name()));
        }
        let mut notes = Vec::new();
        let mut default_refused = false;
        for entry in self.model.field_rules(field, &element)? {
            apply_rule(&mut node, &entry, &mut notes)?;
            default_refused |= RuleProjection::default_value_violates(&entry);
        }
        // A field without presence that is left out stands for its default, which the server then checks.
        let must_be_present = default_refused && field.presence() != FieldPresence::Explicit;
        let mut description: Vec<String> = self
            .model
            .documentation(&element)
            .map(str::to_owned)
            .into_iter()
            .collect();
        if !notes.is_empty() {
            description.push(format!(
                "Enforced by the server and not expressed by this schema: {}.",
                notes.join("; ")
            ));
        }
        if let Value::Object(object) = &mut node {
            if !description.is_empty() {
                object.insert(
                    "description".to_owned(),
                    Value::String(description.join("\n")),
                );
            }
            if !notes.is_empty() {
                object.insert(
                    SERVER_ENFORCED_KEYWORD.to_owned(),
                    Value::Array(notes.into_iter().map(Value::String).collect()),
                );
            }
        }
        Ok((node, must_be_present))
    }

    fn singular(&mut self, kind: SingularKind) -> Result<Value, SchemaError> {
        match kind {
            SingularKind::Scalar(scalar) => Ok(scalar_schema(scalar)),
            SingularKind::Enum(index) => {
                let names: Vec<&str> = self
                    .model
                    .pool()
                    .enumeration(index)
                    .values()
                    .iter()
                    .map(buffa_descriptor::EnumValueDescriptor::name)
                    .collect();
                Ok(json!({ "type": "string", "enum": names }))
            }
            SingularKind::Message(index) => self.reference(index),
        }
    }
}

/// The object of `field_schema` that describes the text values of a field of kind `kind`: the field itself, the
/// items of a list or the values of a map.
fn text_values(field_schema: &mut Value, kind: FieldKind) -> Option<&mut Map<String, Value>> {
    match kind {
        FieldKind::Singular(_) => field_schema,
        FieldKind::List(_) => field_schema.get_mut("items")?,
        FieldKind::Map { .. } => field_schema.get_mut("additionalProperties")?,
    }
    .as_object_mut()
}

/// The definition of a well-known message, `Empty` only.
fn well_known_definition(name: &str) -> Result<Map<String, Value>, SchemaError> {
    if name != EMPTY_MESSAGE {
        return Err(SchemaError::UnsupportedWellKnownType {
            name: name.to_owned(),
        });
    }
    let mut definition = Map::new();
    definition.insert("type".to_owned(), json!("object"));
    definition.insert("additionalProperties".to_owned(), Value::Bool(false));
    Ok(definition)
}

/// The schemas that forbid two members of one oneof being set together.
fn mutual_exclusions(oneof_members: &[Vec<String>]) -> Vec<Value> {
    let mut exclusions = Vec::new();
    for members in oneof_members {
        for (position, first) in members.iter().enumerate() {
            for second in members.iter().skip(position + 1) {
                exclusions.push(json!({ "required": [first, second] }));
            }
        }
    }
    exclusions
}

/// The schema of the keys of a map: `ProtoJSON` writes every key as text.
fn key_schema(key: ScalarType) -> Value {
    match key {
        ScalarType::Bool => json!({ "type": "string", "enum": BOOLEAN_KEYS }),
        ScalarType::Int32
        | ScalarType::Int64
        | ScalarType::Sint32
        | ScalarType::Sint64
        | ScalarType::Sfixed32
        | ScalarType::Sfixed64 => json!({ "type": "string", "pattern": SIGNED_DECIMAL_PATTERN }),
        ScalarType::Uint32 | ScalarType::Uint64 | ScalarType::Fixed32 | ScalarType::Fixed64 => {
            json!({ "type": "string", "pattern": UNSIGNED_DECIMAL_PATTERN })
        }
        _ => json!({ "type": "string" }),
    }
}

/// The schema of a scalar in `ProtoJSON`.
fn scalar_schema(scalar: ScalarType) -> Value {
    match scalar {
        ScalarType::Double | ScalarType::Float => {
            json!({ "anyOf": [{ "type": "number" }, { "enum": NON_FINITE_NUMBERS }] })
        }
        ScalarType::Int32 | ScalarType::Sint32 | ScalarType::Sfixed32 => {
            json!({ "type": "integer", "minimum": i32::MIN, "maximum": i32::MAX })
        }
        ScalarType::Uint32 | ScalarType::Fixed32 => {
            json!({ "type": "integer", "minimum": u32::MIN, "maximum": u32::MAX })
        }
        ScalarType::Int64 | ScalarType::Sint64 | ScalarType::Sfixed64 => json!({
            "type": "string",
            "pattern": SIGNED_DECIMAL_PATTERN,
            "maxLength": MAX_SIGNED_64_CHARACTERS,
        }),
        ScalarType::Uint64 | ScalarType::Fixed64 => json!({
            "type": "string",
            "pattern": UNSIGNED_DECIMAL_PATTERN,
            "maxLength": MAX_UNSIGNED_64_CHARACTERS,
        }),
        ScalarType::Bool => json!({ "type": "boolean" }),
        ScalarType::String => json!({ "type": "string" }),
        ScalarType::Bytes => json!({ "type": "string", "contentEncoding": "base64" }),
    }
}

/// Applies a rule to the node of `field_schema` it concerns: its keywords when exact, a note when the server
/// enforces it.
fn apply_rule(
    field_schema: &mut Value,
    entry: &RuleEntry,
    notes: &mut Vec<String>,
) -> Result<(), SchemaError> {
    let Some(status) = RuleCatalog::status_of(entry.group(), entry.rule()) else {
        return Err(SchemaError::RuleWithoutStatus {
            rule: entry.qualified_name(),
        });
    };
    match status {
        RuleStatus::Exact => {
            let keywords = RuleProjection::exact_keywords(entry).ok_or_else(|| {
                SchemaError::ExactRuleWithoutKeyword {
                    rule: entry.qualified_name(),
                }
            })?;
            if let Some(node) = scope_node(field_schema, entry.scope()) {
                merge_keywords(node, keywords);
            }
        }
        RuleStatus::ServerEnforced => {
            notes.push(RuleProjection::server_note(entry));
            bound_encoded_length(field_schema, entry);
        }
    }
    Ok(())
}

/// The object of `field_schema` that holds the keywords for the values in `scope`.
fn scope_node(field_schema: &mut Value, scope: RuleScope) -> Option<&mut Map<String, Value>> {
    let node = match scope {
        RuleScope::Field => field_schema,
        RuleScope::Items => field_schema.get_mut("items")?,
        RuleScope::MapKeys => field_schema.get_mut("propertyNames")?,
        RuleScope::MapValues => field_schema.get_mut("additionalProperties")?,
    };
    node.as_object_mut()
}

/// Adds `keywords` to `node`.
fn merge_keywords(node: &mut Map<String, Value>, keywords: Map<String, Value>) {
    node.extend(keywords);
}

/// Bounds the base64 text of a bytes value when the server bounds its decoded length: a necessary condition the
/// schema can state although the rule itself it cannot.
fn bound_encoded_length(field_schema: &mut Value, entry: &RuleEntry) {
    let bounds_length = entry.group() == "bytes" && matches!(entry.rule(), "max_len" | "len");
    let Some(bytes) = entry.value().as_unsigned().filter(|_| bounds_length) else {
        return;
    };
    if let Some(node) = scope_node(field_schema, entry.scope()) {
        node.insert(
            "maxLength".to_owned(),
            Value::from(RuleProjection::base64_length_bound(bytes)),
        );
    }
}
