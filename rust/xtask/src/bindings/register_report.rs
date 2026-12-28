use std::fmt;

use super::binding_kind::BindingKind;
use super::bindings_register::BindingsRegister;
use super::member_dependencies::MemberDependencies;
use super::register_violation::RegisterViolation;

/// Outcome of the bindings register check over the workspace members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterReport {
    members_checked: usize,
    violations: Vec<RegisterViolation>,
    permitted_uses: Vec<(String, String)>,
    flagged_for_replacement: Vec<(String, String)>,
}

impl RegisterReport {
    /// Report of `members` checked against `register`.
    #[must_use]
    pub fn assess(register: &BindingsRegister, members: &[MemberDependencies]) -> Self {
        let mut violations = Vec::new();
        let mut permitted_uses = Vec::new();
        for member in members {
            for binding in register.bindings() {
                if !member.dependencies.contains(&binding.crate_name) {
                    continue;
                }
                if binding.allows(&member.member) {
                    permitted_uses.push((binding.crate_name.clone(), member.member.clone()));
                } else {
                    violations.push(RegisterViolation {
                        binding: binding.crate_name.clone(),
                        member: member.member.clone(),
                    });
                }
            }
        }
        let flagged_for_replacement = register
            .bindings()
            .iter()
            .filter(|binding| binding.kind == BindingKind::BindingUser)
            .filter_map(|binding| {
                binding
                    .replacement
                    .as_ref()
                    .map(|replacement| (binding.crate_name.clone(), replacement.clone()))
            })
            .collect();
        Self {
            members_checked: members.len(),
            violations,
            permitted_uses,
            flagged_for_replacement,
        }
    }

    /// Whether every direct use of a registered crate is listed.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }

    /// Direct uses that the register does not list.
    #[must_use]
    pub fn violations(&self) -> &[RegisterViolation] {
        &self.violations
    }

    /// Direct uses the register lists, as `(binding crate, member)` pairs.
    #[must_use]
    pub fn permitted_uses(&self) -> &[(String, String)] {
        &self.permitted_uses
    }
}

impl fmt::Display for RegisterReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            formatter,
            "bindings-register: {} workspace members checked",
            self.members_checked
        )?;
        for (binding, member) in &self.permitted_uses {
            writeln!(
                formatter,
                "bindings-register: {member} uses {binding}, listed"
            )?;
        }
        for (binding, replacement) in &self.flagged_for_replacement {
            writeln!(
                formatter,
                "bindings-register: {binding} flagged for long-term replacement: {replacement}"
            )?;
        }
        for violation in &self.violations {
            writeln!(formatter, "bindings-register: FAILED: {violation}")?;
        }
        if self.passed() {
            writeln!(formatter, "bindings-register: ok")
        } else {
            writeln!(
                formatter,
                "bindings-register: FAILED, {} unlisted uses",
                self.violations.len()
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::RegisterReport;
    use crate::bindings::{BindingsRegister, MemberDependencies};

    const REGISTER: &str = r#"
[[binding]]
crate = "windows-sys"
kind = "operating-system-interface"
reason = "Win32 declarations"

[[binding]]
crate = "interprocess"
kind = "binding-user"
reason = "serves the local endpoint through named pipes"
replacement = "a pure-Rust endpoint with security descriptors"
dependents = ["precision-transport"]
"#;

    fn register() -> BindingsRegister {
        BindingsRegister::parse(REGISTER, Path::new("bindings-register.toml")).unwrap()
    }

    fn member(name: &str, dependencies: &[&str]) -> MemberDependencies {
        MemberDependencies {
            member: name.to_owned(),
            dependencies: dependencies
                .iter()
                .map(|dependency| (*dependency).to_owned())
                .collect::<BTreeSet<_>>(),
        }
    }

    #[test]
    fn a_binding_crate_reached_from_a_member_outside_the_register_fails() {
        let members = [member("precision-attribution", &["serde", "windows-sys"])];
        let report = RegisterReport::assess(&register(), &members);
        assert!(!report.passed());
        assert_eq!(report.violations().len(), 1);
        assert_eq!(report.violations()[0].binding, "windows-sys");
        assert_eq!(report.violations()[0].member, "precision-attribution");
        assert!(report.to_string().contains("FAILED"));
    }

    #[test]
    fn a_listed_member_may_depend_on_the_binding_crate() {
        let members = [member("precision-transport", &["interprocess", "tokio"])];
        let report = RegisterReport::assess(&register(), &members);
        assert!(report.passed());
        assert_eq!(
            report.permitted_uses(),
            [("interprocess".to_owned(), "precision-transport".to_owned())]
        );
    }

    #[test]
    fn a_member_listed_for_one_binding_cannot_depend_on_another() {
        let members = [member(
            "precision-transport",
            &["interprocess", "windows-sys"],
        )];
        let report = RegisterReport::assess(&register(), &members);
        assert!(!report.passed());
        assert_eq!(report.violations().len(), 1);
        assert_eq!(report.violations()[0].binding, "windows-sys");
    }

    #[test]
    fn members_without_a_registered_crate_pass() {
        let members = [
            member("precision-attribution", &["serde", "bon"]),
            member("xtask", &["clap"]),
        ];
        let report = RegisterReport::assess(&register(), &members);
        assert!(report.passed());
        assert!(report.to_string().contains("2 workspace members checked"));
    }

    #[test]
    fn a_binding_user_is_reported_as_flagged_for_replacement() {
        let report = RegisterReport::assess(&register(), &[]);
        let text = report.to_string();
        assert!(
            text.contains("interprocess flagged for long-term replacement: a pure-Rust endpoint"),
            "{text}"
        );
        assert!(!text.contains("windows-sys flagged"), "{text}");
    }
}
