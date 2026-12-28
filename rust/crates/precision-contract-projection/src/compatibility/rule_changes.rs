use std::cmp::Ordering;
use std::collections::BTreeMap;

use buffa_descriptor::FieldDescriptor;

use super::compatibility_report::CompatibilityReport;
use super::constants::NO_EARLIER_RULE;
use super::incompatibility::Incompatibility;
use crate::descriptor::{DescriptorError, DescriptorModel};
use crate::rules::{RuleEntry, RuleScope, RuleValue};

/// Which way a change of the value of a rule makes the rule stricter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    /// A larger value is stricter: a minimum.
    LowerBound,
    /// A smaller value is stricter: a maximum.
    UpperBound,
    /// A smaller set of allowed values is stricter.
    AllowedSet,
    /// A larger set of refused values is stricter.
    RefusedSet,
    /// The rule constrains nothing: an example.
    Informational,
    /// Any other value is a different rule, and so stricter for some input.
    Exact,
}

/// Reports the rules of `after` that are stricter than those of `before` on the same field.
pub(super) fn check_rules(
    models: (&DescriptorModel, &DescriptorModel),
    message: &str,
    fields: (&FieldDescriptor, &FieldDescriptor),
    report: &mut CompatibilityReport,
) -> Result<(), DescriptorError> {
    let (before_model, after_model) = models;
    let (before_field, after_field) = fields;
    let element = format!("{message}.{}", before_field.name());
    let before_rules = keyed(before_model.field_rules(before_field, &element)?);
    let after_rules = keyed(after_model.field_rules(after_field, &element)?);
    for (key, after_entry) in &after_rules {
        let earlier = before_rules.get(key);
        if is_tightened(earlier.map(RuleEntry::value), after_entry) {
            report.push(Incompatibility::ValidationRuleTightened {
                message: message.to_owned(),
                field: before_field.name().to_owned(),
                rule: describe_rule(after_entry),
                before: earlier.map_or_else(
                    || NO_EARLIER_RULE.to_owned(),
                    |entry| entry.value().describe(),
                ),
                after: after_entry.value().describe(),
            });
        }
    }
    Ok(())
}

type RuleKey = (RuleScope, String, String);

fn keyed(entries: Vec<RuleEntry>) -> BTreeMap<RuleKey, RuleEntry> {
    entries
        .into_iter()
        .map(|entry| {
            (
                (
                    entry.scope(),
                    entry.group().to_owned(),
                    entry.rule().to_owned(),
                ),
                entry,
            )
        })
        .collect()
}

fn describe_rule(entry: &RuleEntry) -> String {
    match entry.scope() {
        RuleScope::Field => entry.qualified_name(),
        scope => format!("{scope}: {}", entry.qualified_name()),
    }
}

fn direction_of(rule: &str) -> Direction {
    match rule {
        "min_len" | "min_bytes" | "min_items" | "min_pairs" | "gt" | "gte" => Direction::LowerBound,
        "max_len" | "max_bytes" | "max_items" | "max_pairs" | "lt" | "lte" => Direction::UpperBound,
        "in" => Direction::AllowedSet,
        "not_in" => Direction::RefusedSet,
        "example" => Direction::Informational,
        _ => Direction::Exact,
    }
}

/// Whether `entry` refuses some input that its earlier value, `earlier`, accepted.
fn is_tightened(earlier: Option<&RuleValue>, entry: &RuleEntry) -> bool {
    let direction = direction_of(entry.rule());
    if direction == Direction::Informational {
        return false;
    }
    let Some(earlier) = earlier else {
        return true;
    };
    let now = entry.value();
    if earlier == now {
        return false;
    }
    match direction {
        // Incomparable values are a different rule, and so stricter for some input.
        Direction::LowerBound => {
            matches!(now.compare_number(earlier), Some(Ordering::Greater) | None)
        }
        Direction::UpperBound => matches!(now.compare_number(earlier), Some(Ordering::Less) | None),
        Direction::AllowedSet => !is_superset(now, earlier),
        Direction::RefusedSet => !is_superset(earlier, now),
        Direction::Informational => false,
        Direction::Exact => true,
    }
}

/// Whether the list `larger` holds every value of the list `smaller`.
fn is_superset(larger: &RuleValue, smaller: &RuleValue) -> bool {
    match (larger, smaller) {
        (RuleValue::List(larger), RuleValue::List(smaller)) => {
            smaller.iter().all(|value| larger.contains(value))
        }
        _ => false,
    }
}
