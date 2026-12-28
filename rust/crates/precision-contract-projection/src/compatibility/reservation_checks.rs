use super::compatibility_report::CompatibilityReport;
use super::incompatibility::Incompatibility;
use super::reservations::Reservations;

/// Reports every reservation of `before` that `after` no longer holds.
pub(super) fn check_reservations_kept(
    element: &str,
    before: &Reservations,
    after: &Reservations,
    report: &mut CompatibilityReport,
) {
    for (start, end) in before.ranges() {
        if !after.covers(*start, *end) {
            report.push(Incompatibility::ReservationRemoved {
                element: element.to_owned(),
                reservation: describe_range(*start, *end),
            });
        }
    }
    for name in before.names() {
        if !after.contains_name(name) {
            report.push(Incompatibility::ReservationRemoved {
                element: element.to_owned(),
                reservation: format!("the name {name}"),
            });
        }
    }
}

/// Reports a number or a name `before` reserved that `user` takes again.
pub(super) fn check_not_reused(
    element: &str,
    before: &Reservations,
    number: i64,
    name: &str,
    report: &mut CompatibilityReport,
) {
    if before.contains_number(number) {
        report.push(Incompatibility::ReservedNumberReused {
            element: element.to_owned(),
            number,
            user: name.to_owned(),
        });
    }
    if before.contains_name(name) {
        report.push(Incompatibility::ReservedNameReused {
            element: element.to_owned(),
            name: name.to_owned(),
        });
    }
}

/// What a removed element leaves unreserved in `after`, `None` when both its number and its name are reserved.
pub(super) fn unreserved(after: &Reservations, number: i64, name: &str) -> Option<&'static str> {
    use super::constants::{BOTH_UNRESERVED, NAME_UNRESERVED, NUMBER_UNRESERVED};
    match (after.contains_number(number), after.contains_name(name)) {
        (true, true) => None,
        (true, false) => Some(NAME_UNRESERVED),
        (false, true) => Some(NUMBER_UNRESERVED),
        (false, false) => Some(BOTH_UNRESERVED),
    }
}

fn describe_range(start: i64, end: i64) -> String {
    if end - start == 1 {
        format!("the number {start}")
    } else {
        format!("the numbers {start} to {}", end - 1)
    }
}
