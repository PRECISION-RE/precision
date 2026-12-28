use std::collections::BTreeSet;

use buffa_descriptor::{FieldKind, MessageIndex, SingularKind};

use crate::descriptor::DescriptorModel;

/// The messages the messages named `roots` can carry, the roots included, in a stable order.
///
/// A message is carried through a singular, a repeated or a map field.
pub(super) fn reachable_messages<'a>(
    model: &DescriptorModel,
    roots: impl Iterator<Item = &'a str>,
) -> BTreeSet<MessageIndex> {
    let mut reached = BTreeSet::new();
    let mut pending: Vec<MessageIndex> = roots
        .filter_map(|name| model.pool().message_index(name))
        .collect();
    while let Some(index) = pending.pop() {
        if !reached.insert(index) {
            continue;
        }
        for field in model.pool().message(index).fields() {
            if let Some(next) = message_of(field.kind()) {
                pending.push(next);
            }
        }
    }
    reached
}

/// The message a field of kind `kind` carries, when it carries one.
const fn message_of(kind: FieldKind) -> Option<MessageIndex> {
    match kind {
        FieldKind::Singular(SingularKind::Message(index))
        | FieldKind::List(SingularKind::Message(index))
        | FieldKind::Map {
            value: SingularKind::Message(index),
            ..
        } => Some(index),
        _ => None,
    }
}
