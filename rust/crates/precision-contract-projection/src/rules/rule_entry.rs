use super::rule_scope::RuleScope;
use super::rule_value::RuleValue;

/// One validation rule set on a field: where it applies, which family of rules it belongs to, its name and value.
///
/// The family is the type the rules are written for, `string` or `uint32` for instance, or `field` for the rules
/// that apply to a field of any type, such as `required`.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleEntry {
    scope: RuleScope,
    group: String,
    rule: String,
    value: RuleValue,
}

#[bon::bon]
impl RuleEntry {
    /// The rule `rule` of the family `group`, set to `value` in `scope`.
    #[must_use]
    #[builder]
    pub fn new(scope: RuleScope, group: String, rule: String, value: RuleValue) -> Self {
        Self {
            scope,
            group,
            rule,
            value,
        }
    }

    /// Where the rule applies.
    #[must_use]
    pub const fn scope(&self) -> RuleScope {
        self.scope
    }

    /// The family of rules the rule belongs to.
    #[must_use]
    pub fn group(&self) -> &str {
        &self.group
    }

    /// The name of the rule.
    #[must_use]
    pub fn rule(&self) -> &str {
        &self.rule
    }

    /// The value of the rule.
    #[must_use]
    pub const fn value(&self) -> &RuleValue {
        &self.value
    }

    /// The rule as `group.rule`, as the validation file names it.
    #[must_use]
    pub fn qualified_name(&self) -> String {
        format!("{}.{}", self.group, self.rule)
    }
}
