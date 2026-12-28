use std::collections::BTreeMap;

use buffa_descriptor::{FieldDescriptor, FieldKind, MessageDescriptor, ScalarType, SingularKind};

use super::compatibility_report::CompatibilityReport;
use super::constants::CONTRACT_PACKAGE_PREFIX;
use super::incompatibility::Incompatibility;
use super::reservation_checks::{check_not_reused, check_reservations_kept, unreserved};
use super::reservations::RawIndex;
use super::rule_changes::check_rules;
use crate::descriptor::{DescriptorError, DescriptorModel};

/// Compares every message of the contract in `before` with its namesake in `after`.
pub(super) fn check_messages(
    before: &DescriptorModel,
    after: &DescriptorModel,
    report: &mut CompatibilityReport,
) -> Result<(), DescriptorError> {
    let before_raw = RawIndex::of(before.pool());
    let after_raw = RawIndex::of(after.pool());
    for message in before.pool().messages() {
        let name = message.full_name();
        if !name.starts_with(CONTRACT_PACKAGE_PREFIX) || is_map_entry(message) {
            continue;
        }
        let Some(counterpart) = after.message(name) else {
            report.push(Incompatibility::MessageRemoved {
                message: name.to_owned(),
            });
            continue;
        };
        let before_reservations = before_raw.message_reservations(name);
        let after_reservations = after_raw.message_reservations(name);
        check_reservations_kept(name, &before_reservations, &after_reservations, report);
        check_fields(
            Sides { before, after },
            message,
            counterpart,
            (&before_reservations, &after_reservations),
            report,
        )?;
    }
    Ok(())
}

/// The two versions of the contract being compared.
#[derive(Clone, Copy)]
struct Sides<'a> {
    before: &'a DescriptorModel,
    after: &'a DescriptorModel,
}

fn check_fields(
    sides: Sides<'_>,
    before: &MessageDescriptor,
    after: &MessageDescriptor,
    reservations: (
        &super::reservations::Reservations,
        &super::reservations::Reservations,
    ),
    report: &mut CompatibilityReport,
) -> Result<(), DescriptorError> {
    let (before_reserved, after_reserved) = reservations;
    let message = before.full_name();
    let after_by_number: BTreeMap<u32, &FieldDescriptor> = after
        .fields()
        .iter()
        .map(|field| (field.number(), field))
        .collect();
    let after_by_name: BTreeMap<&str, &FieldDescriptor> = after
        .fields()
        .iter()
        .map(|field| (field.name(), field))
        .collect();

    for field in before.fields() {
        match after_by_number.get(&field.number()) {
            Some(counterpart) => {
                check_field(sides, before, after, field, counterpart, report)?;
            }
            None => match after_by_name.get(field.name()) {
                Some(moved) => report.push(Incompatibility::FieldRenumbered {
                    message: message.to_owned(),
                    field: field.name().to_owned(),
                    before: field.number(),
                    after: moved.number(),
                }),
                None => {
                    if let Some(missing) =
                        unreserved(after_reserved, i64::from(field.number()), field.name())
                    {
                        report.push(Incompatibility::FieldRemoved {
                            message: message.to_owned(),
                            field: field.name().to_owned(),
                            number: field.number(),
                            missing,
                        });
                    }
                }
            },
        }
    }
    for field in after.fields() {
        check_not_reused(
            message,
            before_reserved,
            i64::from(field.number()),
            field.name(),
            report,
        );
    }
    Ok(())
}

fn check_field(
    sides: Sides<'_>,
    before: &MessageDescriptor,
    after: &MessageDescriptor,
    field: &FieldDescriptor,
    counterpart: &FieldDescriptor,
    report: &mut CompatibilityReport,
) -> Result<(), DescriptorError> {
    let message = before.full_name();
    if field.name() != counterpart.name() {
        report.push(Incompatibility::FieldRenamed {
            message: message.to_owned(),
            number: field.number(),
            before: field.name().to_owned(),
            after: counterpart.name().to_owned(),
        });
        return Ok(());
    }
    let before_type = describe_kind(sides.before, field.kind());
    let after_type = describe_kind(sides.after, counterpart.kind());
    if before_type != after_type {
        report.push(Incompatibility::FieldTypeChanged {
            message: message.to_owned(),
            field: field.name().to_owned(),
            before: before_type,
            after: after_type,
        });
    }
    let before_oneof = oneof_of(before, field);
    let after_oneof = oneof_of(after, counterpart);
    if before_oneof != after_oneof {
        report.push(Incompatibility::FieldOneofChanged {
            message: message.to_owned(),
            field: field.name().to_owned(),
            before: before_oneof,
            after: after_oneof,
        });
    }
    if field.presence() != counterpart.presence() {
        report.push(Incompatibility::FieldPresenceChanged {
            message: message.to_owned(),
            field: field.name().to_owned(),
            before: format!("{:?}", field.presence()),
            after: format!("{:?}", counterpart.presence()),
        });
    }
    check_rules(
        (sides.before, sides.after),
        message,
        (field, counterpart),
        report,
    )
}

fn is_map_entry(message: &MessageDescriptor) -> bool {
    message
        .options()
        .and_then(|options| options.map_entry)
        .unwrap_or(false)
}

/// The oneof a field belongs to, leaving out the synthetic oneof of a proto3 optional field.
fn oneof_of(message: &MessageDescriptor, field: &FieldDescriptor) -> Option<String> {
    field
        .oneof_index()
        .and_then(|position| message.oneofs().get(usize::from(position)))
        .filter(|oneof| !oneof.is_synthetic())
        .map(|oneof| oneof.name().to_owned())
}

/// The type of a field as text: its scalar, message or enum, with the repeated and map shapes.
fn describe_kind(model: &DescriptorModel, kind: FieldKind) -> String {
    match kind {
        FieldKind::Singular(kind) => describe_singular(model, kind),
        FieldKind::List(kind) => format!("repeated {}", describe_singular(model, kind)),
        FieldKind::Map { key, value } => format!(
            "map<{}, {}>",
            describe_scalar(key),
            describe_singular(model, value)
        ),
    }
}

fn describe_singular(model: &DescriptorModel, kind: SingularKind) -> String {
    match kind {
        SingularKind::Scalar(scalar) => describe_scalar(scalar).to_owned(),
        SingularKind::Enum(index) => model.pool().enumeration(index).full_name().to_owned(),
        SingularKind::Message(index) => model.pool().message(index).full_name().to_owned(),
    }
}

const fn describe_scalar(scalar: ScalarType) -> &'static str {
    match scalar {
        ScalarType::Double => "double",
        ScalarType::Float => "float",
        ScalarType::Int64 => "int64",
        ScalarType::Uint64 => "uint64",
        ScalarType::Int32 => "int32",
        ScalarType::Fixed64 => "fixed64",
        ScalarType::Fixed32 => "fixed32",
        ScalarType::Bool => "bool",
        ScalarType::String => "string",
        ScalarType::Bytes => "bytes",
        ScalarType::Uint32 => "uint32",
        ScalarType::Sfixed32 => "sfixed32",
        ScalarType::Sfixed64 => "sfixed64",
        ScalarType::Sint32 => "sint32",
        ScalarType::Sint64 => "sint64",
    }
}
