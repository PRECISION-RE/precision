use std::path::Path;

use serde::Deserialize;

use super::banned_crate::BannedCrate;
use super::error::DenyPolicyError;

/// Targets and banned crates of the `cargo deny` policy, the single source for the purity gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DenyPolicy {
    targets: Vec<String>,
    banned_crates: Vec<BannedCrate>,
}

#[derive(Deserialize)]
struct PolicyFile {
    graph: GraphSection,
    bans: BansSection,
}

#[derive(Deserialize)]
struct GraphSection {
    #[serde(default)]
    targets: Vec<String>,
}

#[derive(Deserialize)]
struct BansSection {
    #[serde(default)]
    deny: Vec<BannedCrate>,
}

impl DenyPolicy {
    /// Policy read from the file at `path`.
    ///
    /// # Errors
    ///
    /// [`DenyPolicyError`] when the file cannot be read, is malformed or declares no graph target.
    pub fn read(path: &Path) -> Result<Self, DenyPolicyError> {
        let text = std::fs::read_to_string(path).map_err(|source| DenyPolicyError::Read {
            path: path.to_owned(),
            source,
        })?;
        Self::parse(&text, path)
    }

    /// Policy parsed from `text`, the content of the file at `path`.
    ///
    /// # Errors
    ///
    /// [`DenyPolicyError::Malformed`] when `text` is not a policy, [`DenyPolicyError::NoTargets`]
    /// when it declares no graph target.
    pub fn parse(text: &str, path: &Path) -> Result<Self, DenyPolicyError> {
        let file: PolicyFile =
            toml::from_str(text).map_err(|source| DenyPolicyError::Malformed {
                path: path.to_owned(),
                source,
            })?;
        if file.graph.targets.is_empty() {
            return Err(DenyPolicyError::NoTargets {
                path: path.to_owned(),
            });
        }
        Ok(Self {
            targets: file.graph.targets,
            banned_crates: file.bans.deny,
        })
    }

    /// Target triples the dependency graph is resolved for.
    #[must_use]
    pub fn targets(&self) -> &[String] {
        &self.targets
    }

    /// Crates the policy bans.
    #[must_use]
    pub fn banned_crates(&self) -> &[BannedCrate] {
        &self.banned_crates
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{DenyPolicy, DenyPolicyError};

    const POLICY: &str = r#"
[graph]
targets = ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]

[bans]
multiple-versions = "allow"
deny = [
  { crate = "cc", reason = "compiles C" },
  { crate = "ring", reason = "compiles C and assembly", use-instead = "rustls-graviola" },
]

[bans.build]
allow-build-scripts = ["serde"]
"#;

    #[test]
    fn the_targets_and_the_banned_crates_are_read_from_the_policy() {
        let policy = DenyPolicy::parse(POLICY, Path::new("deny.toml")).unwrap();
        assert_eq!(
            policy.targets(),
            ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]
        );
        let names: Vec<_> = policy
            .banned_crates()
            .iter()
            .map(|banned| banned.name.as_str())
            .collect();
        assert_eq!(names, ["cc", "ring"]);
        assert_eq!(policy.banned_crates()[0].reason, "compiles C");
    }

    #[test]
    fn a_policy_without_a_graph_target_is_refused() {
        let text = "[graph]\n[bans]\ndeny = []\n";
        assert!(matches!(
            DenyPolicy::parse(text, Path::new("deny.toml")),
            Err(DenyPolicyError::NoTargets { .. })
        ));
    }

    #[test]
    fn a_text_that_is_not_a_policy_is_refused_naming_the_file() {
        let error = DenyPolicy::parse("not toml = = =", Path::new("deny.toml")).unwrap_err();
        assert!(
            matches!(&error, DenyPolicyError::Malformed { path, .. } if path == Path::new("deny.toml"))
        );
    }

    #[test]
    fn a_missing_file_is_reported_with_its_path() {
        let error = DenyPolicy::read(Path::new("no-such-directory/deny.toml")).unwrap_err();
        assert!(matches!(error, DenyPolicyError::Read { .. }));
    }
}
