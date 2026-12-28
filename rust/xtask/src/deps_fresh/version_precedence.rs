use std::cmp::Ordering;

use semver::{BuildMetadata, Version};

/// Order of two versions by semantic-version precedence, which ignores build metadata.
pub(super) fn compare_precedence(left: &Version, right: &Version) -> Ordering {
    without_build(left).cmp(&without_build(right))
}

fn without_build(version: &Version) -> Version {
    Version {
        build: BuildMetadata::EMPTY,
        ..version.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use semver::Version;

    use super::compare_precedence;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn a_pre_release_of_a_higher_core_version_is_newer_than_a_stable_release() {
        assert_eq!(
            compare_precedence(&version("0.23.45"), &version("0.24.0-dev.1")),
            Ordering::Less
        );
    }

    #[test]
    fn a_pre_release_precedes_its_own_stable_release() {
        assert_eq!(
            compare_precedence(&version("1.0.0-alpha.5"), &version("1.0.0")),
            Ordering::Less
        );
    }

    #[test]
    fn build_metadata_does_not_change_precedence() {
        assert_eq!(
            compare_precedence(&version("1.1.6+spec-1.0.0"), &version("1.1.6+spec-1.1.0")),
            Ordering::Equal
        );
    }
}
