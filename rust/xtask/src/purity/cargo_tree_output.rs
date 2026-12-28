use std::collections::BTreeSet;

use semver::Version;

use super::constants::MAX_ECHOED_LINE_CHARS;
use super::error::PurityError;
use super::resolved_package::ResolvedPackage;

fn echoed(line: &str) -> String {
    line.chars().take(MAX_ECHOED_LINE_CHARS).collect()
}

/// Packages listed by `cargo tree --prefix none --format "{p}"`, duplicates merged.
///
/// # Errors
///
/// [`PurityError::UnrecognisedTreeLine`] or [`PurityError::InvalidVersion`] for a line that is not a package.
pub(super) fn parse_cargo_tree(output: &str) -> Result<BTreeSet<ResolvedPackage>, PurityError> {
    let mut packages = BTreeSet::new();
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let mut tokens = line.split_whitespace();
        let (Some(name), Some(version_token)) = (tokens.next(), tokens.next()) else {
            return Err(PurityError::UnrecognisedTreeLine { line: echoed(line) });
        };
        let Some(version_text) = version_token.strip_prefix('v') else {
            return Err(PurityError::UnrecognisedTreeLine { line: echoed(line) });
        };
        let version =
            Version::parse(version_text).map_err(|source| PurityError::InvalidVersion {
                line: echoed(line),
                source,
            })?;
        packages.insert(ResolvedPackage {
            name: name.to_owned(),
            version,
        });
    }
    Ok(packages)
}

#[cfg(test)]
mod tests {
    use super::{PurityError, parse_cargo_tree};

    const TREE_OUTPUT: &str = "\
precision-attribution v0.0.0 (C:\\example\\precision\\rust\\crates\\precision-attribution)
bon v3.10.2
bon-macros v3.10.2 (proc-macro)
syn v3.0.6
syn v3.0.6 (*)

xtask v0.0.0 (C:\\example\\precision\\rust\\xtask)
syn v3.0.6
windows-sys v0.61.2
";

    #[test]
    fn every_package_is_listed_once_with_its_version() {
        let packages = parse_cargo_tree(TREE_OUTPUT).unwrap();
        let listed: Vec<String> = packages.iter().map(ToString::to_string).collect();
        assert_eq!(
            listed,
            [
                "bon 3.10.2",
                "bon-macros 3.10.2",
                "precision-attribution 0.0.0",
                "syn 3.0.6",
                "windows-sys 0.61.2",
                "xtask 0.0.0",
            ]
        );
    }

    #[test]
    fn two_versions_of_one_package_are_both_listed() {
        let packages = parse_cargo_tree("syn v2.0.119\nsyn v3.0.6\n").unwrap();
        assert_eq!(packages.len(), 2);
    }

    #[test]
    fn a_line_without_a_version_is_refused() {
        assert!(matches!(
            parse_cargo_tree("serde\n"),
            Err(PurityError::UnrecognisedTreeLine { .. })
        ));
    }

    #[test]
    fn a_second_token_that_is_not_a_version_is_refused() {
        assert!(matches!(
            parse_cargo_tree("serde (proc-macro)\n"),
            Err(PurityError::UnrecognisedTreeLine { .. })
        ));
    }

    #[test]
    fn a_version_that_is_not_semantic_is_refused() {
        assert!(matches!(
            parse_cargo_tree("serde v1.x\n"),
            Err(PurityError::InvalidVersion { .. })
        ));
    }

    #[test]
    fn an_empty_output_lists_no_package() {
        assert!(parse_cargo_tree("").unwrap().is_empty());
    }
}
