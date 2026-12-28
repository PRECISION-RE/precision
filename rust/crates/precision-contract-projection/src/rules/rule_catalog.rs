use super::rule_status::RuleStatus;

use super::constants::{
    BOUNDED_NUMERIC_GROUPS, EXACT_STRING_RULES, EXAMPLE_RULE, FIELD_GROUP, FLOATING_GROUPS,
    NUMERIC_BOUNDS, NUMERIC_SETS, SERVER_BYTES_RULES, SERVER_STRING_RULES, STRUCTURED_GROUPS,
    WIDE_NUMERIC_GROUPS,
};

/// The status of every validation rule the contract may use.
///
/// A rule the catalog does not list has no projection status, and the contract guardrails refuse a field that
/// carries it: a rule is added here, with the way it reaches the schema, before a contract may use it.
#[derive(Debug, Clone, Copy)]
pub struct RuleCatalog;

impl RuleCatalog {
    /// The status of the rule `rule` of the family `group`, `None` when the catalog does not know the rule.
    #[must_use]
    pub fn status_of(group: &str, rule: &str) -> Option<RuleStatus> {
        if group == FIELD_GROUP {
            return matches!(rule, "cel" | "cel_expression" | "required" | "ignore")
                .then_some(RuleStatus::ServerEnforced);
        }
        if BOUNDED_NUMERIC_GROUPS.contains(&group) {
            return Self::bounded_numeric(group, rule);
        }
        if WIDE_NUMERIC_GROUPS.contains(&group) {
            return Self::wide_numeric(rule);
        }
        match group {
            "bool" => Self::boolean(rule),
            "string" => Self::string(rule),
            "bytes" => Self::bytes(rule),
            "enum" => Self::enumeration(rule),
            "repeated" => Self::repeated(rule),
            "map" => Self::map(rule),
            group if STRUCTURED_GROUPS.contains(&group) => Self::structured(group, rule),
            _ => None,
        }
    }

    /// Whether `group` is a family of rules over 64-bit values.
    pub(crate) fn is_wide_numeric(group: &str) -> bool {
        WIDE_NUMERIC_GROUPS.contains(&group)
    }

    fn bounded_numeric(group: &str, rule: &str) -> Option<RuleStatus> {
        if NUMERIC_BOUNDS.contains(&rule) || rule == EXAMPLE_RULE {
            Some(RuleStatus::Exact)
        } else if NUMERIC_SETS.contains(&rule)
            || (rule == "finite" && FLOATING_GROUPS.contains(&group))
        {
            Some(RuleStatus::ServerEnforced)
        } else {
            None
        }
    }

    fn wide_numeric(rule: &str) -> Option<RuleStatus> {
        if rule == EXAMPLE_RULE {
            Some(RuleStatus::Exact)
        } else if NUMERIC_BOUNDS.contains(&rule) || NUMERIC_SETS.contains(&rule) {
            Some(RuleStatus::ServerEnforced)
        } else {
            None
        }
    }

    fn boolean(rule: &str) -> Option<RuleStatus> {
        matches!(rule, "const" | "example").then_some(RuleStatus::Exact)
    }

    fn string(rule: &str) -> Option<RuleStatus> {
        if EXACT_STRING_RULES.contains(&rule) || rule == EXAMPLE_RULE {
            Some(RuleStatus::Exact)
        } else if SERVER_STRING_RULES.contains(&rule) {
            Some(RuleStatus::ServerEnforced)
        } else {
            None
        }
    }

    fn bytes(rule: &str) -> Option<RuleStatus> {
        if SERVER_BYTES_RULES.contains(&rule) || rule == EXAMPLE_RULE {
            Some(RuleStatus::ServerEnforced)
        } else {
            None
        }
    }

    fn enumeration(rule: &str) -> Option<RuleStatus> {
        match rule {
            "defined_only" | "example" => Some(RuleStatus::Exact),
            "const" | "in" | "not_in" => Some(RuleStatus::ServerEnforced),
            _ => None,
        }
    }

    fn repeated(rule: &str) -> Option<RuleStatus> {
        match rule {
            "min_items" | "max_items" => Some(RuleStatus::Exact),
            "unique" => Some(RuleStatus::ServerEnforced),
            _ => None,
        }
    }

    fn map(rule: &str) -> Option<RuleStatus> {
        matches!(rule, "min_pairs" | "max_pairs").then_some(RuleStatus::Exact)
    }

    fn structured(group: &str, rule: &str) -> Option<RuleStatus> {
        match (group, rule) {
            ("any", "in" | "not_in") => Some(RuleStatus::ServerEnforced),
            ("any", _) => None,
            (
                _,
                "const" | "in" | "not_in" | "lt" | "lte" | "gt" | "gte" | "lt_now" | "gt_now"
                | "within" | "example",
            ) => Some(RuleStatus::ServerEnforced),
            _ => None,
        }
    }
}
