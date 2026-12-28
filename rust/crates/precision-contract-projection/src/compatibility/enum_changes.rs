use std::collections::BTreeMap;

use buffa_descriptor::EnumValueDescriptor;

use super::compatibility_report::CompatibilityReport;
use super::constants::CONTRACT_PACKAGE_PREFIX;
use super::incompatibility::Incompatibility;
use super::reservation_checks::{check_not_reused, check_reservations_kept, unreserved};
use super::reservations::RawIndex;
use crate::descriptor::DescriptorModel;

/// Compares every enum of the contract in `before` with its namesake in `after`.
pub(super) fn check_enums(
    before: &DescriptorModel,
    after: &DescriptorModel,
    report: &mut CompatibilityReport,
) {
    let before_raw = RawIndex::of(before.pool());
    let after_raw = RawIndex::of(after.pool());
    for enumeration in before.pool().enums() {
        let name = enumeration.full_name();
        if !name.starts_with(CONTRACT_PACKAGE_PREFIX) {
            continue;
        }
        let Some(counterpart) = after.pool().enum_by_name(name) else {
            report.push(Incompatibility::EnumRemoved {
                enumeration: name.to_owned(),
            });
            continue;
        };
        let before_reserved = before_raw.enum_reservations(name);
        let after_reserved = after_raw.enum_reservations(name);
        check_reservations_kept(name, &before_reserved, &after_reserved, report);

        let after_by_number: BTreeMap<i32, &EnumValueDescriptor> = counterpart
            .values()
            .iter()
            .map(|value| (value.number(), value))
            .collect();
        let after_by_name: BTreeMap<&str, &EnumValueDescriptor> = counterpart
            .values()
            .iter()
            .map(|value| (value.name(), value))
            .collect();
        for value in enumeration.values() {
            match after_by_number.get(&value.number()) {
                Some(renamed) if renamed.name() != value.name() => {
                    report.push(Incompatibility::EnumValueRenamed {
                        enumeration: name.to_owned(),
                        number: value.number(),
                        before: value.name().to_owned(),
                        after: renamed.name().to_owned(),
                    });
                }
                Some(_) => {}
                None => match after_by_name.get(value.name()) {
                    Some(moved) => report.push(Incompatibility::EnumValueRenumbered {
                        enumeration: name.to_owned(),
                        value: value.name().to_owned(),
                        before: value.number(),
                        after: moved.number(),
                    }),
                    None => {
                        if let Some(missing) =
                            unreserved(&after_reserved, i64::from(value.number()), value.name())
                        {
                            report.push(Incompatibility::EnumValueRemoved {
                                enumeration: name.to_owned(),
                                value: value.name().to_owned(),
                                number: value.number(),
                                missing,
                            });
                        }
                    }
                },
            }
        }
        for value in counterpart.values() {
            check_not_reused(
                name,
                &before_reserved,
                i64::from(value.number()),
                value.name(),
                report,
            );
        }
    }
}
