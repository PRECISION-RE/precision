use std::collections::BTreeSet;

use buffa_descriptor::{
    FieldDescriptor, FieldKind, MessageDescriptor, MessageIndex, ScalarType, SingularKind,
};

use super::constants::{CLOSING_RULES, UNDECLARING_PACKAGES};
use super::message_reach::reachable_messages;
use crate::descriptor::{DescriptorError, DescriptorModel, Operation, TextOrigin};

/// A field whose origin of text the guardrails examine.
pub(super) struct TextField<'a> {
    pub(super) message: &'a MessageDescriptor,
    pub(super) field: &'a FieldDescriptor,
    /// The origin declared, `None` when the field declares none or leaves it unspecified.
    pub(super) origin: Option<TextOrigin>,
    /// Whether a request can carry the message.
    pub(super) requested: bool,
    /// Whether an answer or a refusal can carry the message: every message but those only requests reach, a detail
    /// a refusal carries and what it holds included.
    pub(super) answered: bool,
}

impl TextField<'_> {
    /// Whether the field carries a string or bytes, in itself, in its items or in its keys and values.
    pub(super) fn holds_text(&self) -> bool {
        let value = match self.field.kind() {
            FieldKind::Singular(value) | FieldKind::List(value) => value,
            FieldKind::Map { key, value } => {
                if matches!(key, ScalarType::String) {
                    return true;
                }
                value
            }
        };
        matches!(
            value,
            SingularKind::Scalar(ScalarType::String | ScalarType::Bytes)
        )
    }

    /// Whether the field is a map whose keys are text.
    pub(super) fn has_text_keys(&self) -> bool {
        matches!(
            self.field.kind(),
            FieldKind::Map {
                key: ScalarType::String,
                ..
            }
        )
    }

    /// Whether a rule of the contract fixes the texts of the field: a pattern or a closed list.
    pub(super) fn is_closed(&self, model: &DescriptorModel) -> Result<bool, DescriptorError> {
        let rules = model.field_rules(self.field, &self.element())?;
        Ok(rules.iter().any(|entry| {
            CLOSING_RULES
                .iter()
                .any(|&(group, rule)| entry.group() == group && entry.rule() == rule)
        }))
    }

    /// Full name of the field: its message, a dot and its name.
    pub(super) fn element(&self) -> String {
        format!("{}.{}", self.message.full_name(), self.field.name())
    }
}

/// Every field of the messages of the contract that declare origins, in declaration order.
///
/// Those of the vocabularies the contract builds on declare none, nor does the entry of a map, whose origin the
/// map field declares.
pub(super) fn text_fields<'a>(
    model: &'a DescriptorModel,
    operations: &[Operation],
) -> Result<Vec<TextField<'a>>, DescriptorError> {
    let requested: BTreeSet<MessageIndex> =
        reachable_messages(model, operations.iter().map(Operation::input));
    let mut details = Vec::new();
    for message in model.pool().messages() {
        if model.is_refusal_detail(message)? {
            details.push(message.full_name());
        }
    }
    let answered = reachable_messages(
        model,
        operations
            .iter()
            .map(Operation::output)
            .chain(details.iter().copied()),
    );
    let mut found = Vec::new();
    for message in model
        .pool()
        .messages()
        .iter()
        .filter(|message| is_declaring(message))
    {
        let index = model.pool().message_index(message.full_name());
        let holds = |set: &BTreeSet<MessageIndex>| index.is_some_and(|index| set.contains(&index));
        let in_request = holds(&requested);
        let in_answer = holds(&answered) || !in_request;
        for field in message.fields() {
            let element = format!("{}.{}", message.full_name(), field.name());
            found.push(TextField {
                message,
                field,
                origin: model
                    .text_origin(field, &element)?
                    .filter(|origin| *origin != TextOrigin::Unspecified),
                requested: in_request,
                answered: in_answer,
            });
        }
    }
    Ok(found)
}

fn is_declaring(message: &MessageDescriptor) -> bool {
    message
        .options()
        .is_none_or(|options| options.map_entry != Some(true))
        && !UNDECLARING_PACKAGES
            .iter()
            .any(|package| message.full_name().starts_with(package))
}
