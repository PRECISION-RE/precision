use std::collections::BTreeMap;
use std::path::Path;

use semver::VersionReq;
use serde::Deserialize;

use super::error::DepsFreshError;

#[derive(Deserialize)]
struct ManifestFile {
    workspace: Option<WorkspaceSection>,
}

#[derive(Deserialize)]
struct WorkspaceSection {
    #[serde(default)]
    dependencies: BTreeMap<String, Declaration>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Declaration {
    Requirement(String),
    Table {
        version: Option<String>,
        package: Option<String>,
    },
}

/// Registry requirements declared in `[workspace.dependencies]`, as `(crate name, requirement)`.
///
/// Entries without a version, such as path entries, are skipped.
///
/// # Errors
///
/// [`DepsFreshError`] when the manifest cannot be read, is malformed or holds an invalid requirement.
pub(super) fn read_declared_requirements(
    manifest: &Path,
) -> Result<Vec<(String, VersionReq)>, DepsFreshError> {
    let text =
        std::fs::read_to_string(manifest).map_err(|source| DepsFreshError::ManifestRead {
            path: manifest.to_owned(),
            source,
        })?;
    parse_declared_requirements(&text, manifest)
}

fn parse_declared_requirements(
    text: &str,
    manifest: &Path,
) -> Result<Vec<(String, VersionReq)>, DepsFreshError> {
    let file: ManifestFile =
        toml::from_str(text).map_err(|source| DepsFreshError::ManifestMalformed {
            path: manifest.to_owned(),
            source: Box::new(source).into(),
        })?;
    let mut declared = Vec::new();
    let table = file
        .workspace
        .map_or_default(|workspace| workspace.dependencies);
    for (key, declaration) in table {
        let (name, requirement) = match declaration {
            Declaration::Requirement(requirement) => (key, requirement),
            Declaration::Table {
                version: Some(requirement),
                package,
            } => (package.unwrap_or(key), requirement),
            Declaration::Table { version: None, .. } => continue,
        };
        let parsed = VersionReq::parse(&requirement).map_err(|source| {
            DepsFreshError::InvalidDeclaredRequirement {
                crate_name: name.clone(),
                requirement: requirement.clone(),
                source,
            }
        })?;
        declared.push((name, parsed));
    }
    Ok(declared)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{DepsFreshError, parse_declared_requirements};

    const MANIFEST: &str = r#"
[workspace]
members = ["crates/*"]

[workspace.dependencies]
serde = { version = "1.0.229", features = ["derive"] }
anyhow = "1.0.104"
precision-attribution = { path = "crates/precision-attribution" }
alias = { version = "=0.9.2", package = "real-name" }
"#;

    fn parse(text: &str) -> Result<Vec<(String, String)>, DepsFreshError> {
        parse_declared_requirements(text, Path::new("Cargo.toml")).map(|declared| {
            declared
                .into_iter()
                .map(|(name, req)| (name, req.to_string()))
                .collect()
        })
    }

    #[test]
    fn registry_requirements_are_read_with_the_real_crate_name() {
        assert_eq!(
            parse(MANIFEST).unwrap(),
            [
                ("real-name".to_owned(), "=0.9.2".to_owned()),
                ("anyhow".to_owned(), "^1.0.104".to_owned()),
                ("serde".to_owned(), "^1.0.229".to_owned()),
            ]
        );
    }

    #[test]
    fn a_path_entry_is_skipped() {
        let names: Vec<String> = parse(MANIFEST)
            .unwrap()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert!(!names.contains(&"precision-attribution".to_owned()));
    }

    #[test]
    fn a_manifest_without_a_workspace_table_declares_nothing() {
        assert_eq!(parse("[package]\nname = \"x\"\n").unwrap(), []);
    }

    #[test]
    fn an_invalid_requirement_is_reported_with_its_crate() {
        let error = parse("[workspace.dependencies]\nserde = \"not a requirement\"\n").unwrap_err();
        assert!(matches!(
            &error,
            DepsFreshError::InvalidDeclaredRequirement { crate_name, .. } if crate_name == "serde"
        ));
    }
}
