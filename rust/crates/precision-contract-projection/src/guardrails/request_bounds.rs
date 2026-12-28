use buffa_descriptor::{FieldDescriptor, FieldKind, ScalarType, SingularKind};

use super::bounded_kind::BoundedKind;
use super::error::GuardrailViolation;
use super::guardrail_report::GuardrailReport;
use super::message_reach::reachable_messages;
use crate::descriptor::{DescriptorError, DescriptorModel, Operation};
use crate::rules::{RuleEntry, RuleScope};

/// Checks that every string and bytes field a request can carry bounds its length.
///
/// The fields examined are those of the request message of each operation and of every message reachable from it
/// through singular, repeated and map fields; for a repeated field the bound is on its elements, for a map on its
/// keys and values.
pub(super) fn check_request_bounds(
    model: &DescriptorModel,
    operations: &[Operation],
    report: &mut GuardrailReport,
) -> Result<(), DescriptorError> {
    for index in reachable_messages(model, operations.iter().map(Operation::input)) {
        let message = model.pool().message(index);
        for field in message.fields() {
            let element = format!("{}.{}", message.full_name(), field.name());
            let rules = model.field_rules(field, &element)?;
            for (kind, scope) in bounded_values(field) {
                if !is_bounded(&rules, kind, scope) {
                    report.push(GuardrailViolation::UnboundedRequestField {
                        message: message.full_name().to_owned(),
                        field: field.name().to_owned(),
                        kind,
                        scope,
                    });
                }
            }
        }
    }
    Ok(())
}

/// The values of `field` whose length the contract must bound, with the scope of the bound.
fn bounded_values(field: &FieldDescriptor) -> Vec<(BoundedKind, RuleScope)> {
    let mut values = Vec::new();
    match field.kind() {
        FieldKind::Singular(kind) => push_value(&mut values, kind, RuleScope::Field),
        FieldKind::List(kind) => push_value(&mut values, kind, RuleScope::Items),
        FieldKind::Map { key, value } => {
            if key == ScalarType::String {
                values.push((BoundedKind::String, RuleScope::MapKeys));
            }
            push_value(&mut values, value, RuleScope::MapValues);
        }
    }
    values
}

fn push_value(values: &mut Vec<(BoundedKind, RuleScope)>, kind: SingularKind, scope: RuleScope) {
    match kind {
        SingularKind::Scalar(ScalarType::String) => values.push((BoundedKind::String, scope)),
        SingularKind::Scalar(ScalarType::Bytes) => values.push((BoundedKind::Bytes, scope)),
        _ => {}
    }
}

/// Whether `rules` bound the length of the values of `kind` in `scope`.
fn is_bounded(rules: &[RuleEntry], kind: BoundedKind, scope: RuleScope) -> bool {
    rules.iter().any(|entry| {
        entry.scope() == scope
            && entry.group() == kind.group()
            && kind.bounding_rules().contains(&entry.rule())
    })
}
