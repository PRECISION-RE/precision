use buffa::editions::FieldPresence;
use buffa_descriptor::{FieldDescriptor, FieldKind, MessageDescriptor, ScalarType, SingularKind};

use super::argument_kind::ArgumentKind;
use super::cardinality::Cardinality;
use super::cli_argument::CliArgument;
use crate::descriptor::{DescriptorError, DescriptorModel};
use crate::rules::{FIELD_GROUP, RuleScope, RuleValue};

/// The arguments of the command whose request message is `message`: one per field, in declaration order.
pub(super) fn arguments_of(
    model: &DescriptorModel,
    message: &MessageDescriptor,
) -> Result<Vec<CliArgument>, DescriptorError> {
    arguments_within(model, message, &mut vec![message.full_name().to_owned()])
}

/// The arguments of the fields of `message`, `path` being the messages being expanded around it.
fn arguments_within(
    model: &DescriptorModel,
    message: &MessageDescriptor,
    path: &mut Vec<String>,
) -> Result<Vec<CliArgument>, DescriptorError> {
    message
        .fields()
        .iter()
        .map(|field| argument_of(model, message, field, path))
        .collect()
}

fn argument_of(
    model: &DescriptorModel,
    message: &MessageDescriptor,
    field: &FieldDescriptor,
    path: &mut Vec<String>,
) -> Result<CliArgument, DescriptorError> {
    let (kind, cardinality) = match field.kind() {
        FieldKind::Singular(kind) => (
            kind_of(model, kind),
            if field.presence() == FieldPresence::Explicit {
                Cardinality::Optional
            } else {
                Cardinality::Single
            },
        ),
        FieldKind::List(kind) => (kind_of(model, kind), Cardinality::Repeated),
        FieldKind::Map { key, value } => (
            kind_of(model, value),
            Cardinality::Map {
                key: scalar_kind(key),
            },
        ),
    };
    let oneof = field
        .oneof_index()
        .and_then(|position| message.oneofs().get(usize::from(position)))
        .filter(|oneof| !oneof.is_synthetic());
    let group_required = oneof
        .map(|oneof| {
            model.oneof_required(oneof, &format!("{}.{}", message.full_name(), oneof.name()))
        })
        .transpose()?
        .unwrap_or(false);
    let message_required = matches!(field.kind(), FieldKind::Singular(SingularKind::Message(_)))
        && model
            .field_rules(field, &format!("{}.{}", message.full_name(), field.name()))?
            .iter()
            .any(|rule| {
                rule.scope() == RuleScope::Field
                    && rule.group() == FIELD_GROUP
                    && rule.rule() == "required"
                    && rule.value() == &RuleValue::Bool(true)
            });
    let members = members_of(model, &kind, path)?;
    Ok(CliArgument::builder()
        .name(field.name().replace('_', "-"))
        .field(field.name().to_owned())
        .json_name(field.json_name().to_owned())
        .kind(kind)
        .cardinality(cardinality)
        .maybe_description(
            model
                .documentation(&format!("{}.{}", message.full_name(), field.name()))
                .map(str::to_owned),
        )
        .maybe_exclusive_group(oneof.map(|oneof| oneof.name().to_owned()))
        .exclusive_group_required(group_required)
        .message_required(message_required)
        .members(members)
        .build())
}

/// The arguments of the fields of the message `kind` names, none for another kind or for a message already being
/// expanded.
fn members_of(
    model: &DescriptorModel,
    kind: &ArgumentKind,
    path: &mut Vec<String>,
) -> Result<Vec<CliArgument>, DescriptorError> {
    let ArgumentKind::Message(name) = kind else {
        return Ok(Vec::new());
    };
    if path.contains(name) {
        return Ok(Vec::new());
    }
    let Some(nested) = model.message(name) else {
        return Ok(Vec::new());
    };
    path.push(name.clone());
    let members = arguments_within(model, nested, path);
    path.pop();
    members
}

fn kind_of(model: &DescriptorModel, kind: SingularKind) -> ArgumentKind {
    match kind {
        SingularKind::Scalar(scalar) => scalar_kind(scalar),
        SingularKind::Enum(index) => ArgumentKind::Enumeration(
            model
                .pool()
                .enumeration(index)
                .values()
                .iter()
                .map(|value| value.name().to_owned())
                .collect(),
        ),
        SingularKind::Message(index) => {
            ArgumentKind::Message(model.pool().message(index).full_name().to_owned())
        }
    }
}

fn scalar_kind(scalar: ScalarType) -> ArgumentKind {
    match scalar {
        ScalarType::String => ArgumentKind::Text,
        ScalarType::Bytes => ArgumentKind::Bytes,
        ScalarType::Bool => ArgumentKind::Boolean,
        ScalarType::Int32 | ScalarType::Sint32 | ScalarType::Sfixed32 => ArgumentKind::Signed32,
        ScalarType::Uint32 | ScalarType::Fixed32 => ArgumentKind::Unsigned32,
        ScalarType::Int64 | ScalarType::Sint64 | ScalarType::Sfixed64 => ArgumentKind::Signed64,
        ScalarType::Uint64 | ScalarType::Fixed64 => ArgumentKind::Unsigned64,
        ScalarType::Float => ArgumentKind::Float,
        ScalarType::Double => ArgumentKind::Double,
    }
}
