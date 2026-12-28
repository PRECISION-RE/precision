use precision_binary_model::InputIdentity;
use precision_fixtures::NativeSemanticsReceipt;
use semver::Version;

use super::NativeSemanticsError;
use super::constants::{DIGEST_KEY, VERSION_KEY};

/// Committed analysis-semantics version and its complete native-output identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NativeSemanticsBaseline {
    pub version: Version,
    pub digest: InputIdentity,
}

impl NativeSemanticsBaseline {
    pub(super) fn parse(text: &str) -> Result<Self, NativeSemanticsError> {
        let mut version = None;
        let mut digest = None;
        for (line, entry) in text.lines().enumerate() {
            let Some((key, value)) = entry.split_once(' ') else {
                return Err(NativeSemanticsError::MissingDelimiter { line: line + 1 });
            };
            match key {
                VERSION_KEY if version.is_none() => {
                    version = Some(value.parse().map_err(NativeSemanticsError::Version)?);
                }
                DIGEST_KEY if digest.is_none() => {
                    digest = Some(value.parse().map_err(NativeSemanticsError::Digest)?);
                }
                VERSION_KEY => {
                    return Err(NativeSemanticsError::DuplicateField {
                        field: VERSION_KEY,
                        line: line + 1,
                    });
                }
                DIGEST_KEY => {
                    return Err(NativeSemanticsError::DuplicateField {
                        field: DIGEST_KEY,
                        line: line + 1,
                    });
                }
                _ => {
                    return Err(NativeSemanticsError::UnknownField {
                        field: key.to_owned(),
                        line: line + 1,
                    });
                }
            }
        }
        Ok(Self {
            version: version.ok_or(NativeSemanticsError::MissingField { field: VERSION_KEY })?,
            digest: digest.ok_or(NativeSemanticsError::MissingField { field: DIGEST_KEY })?,
        })
    }

    pub(super) fn matches(&self, actual: &NativeSemanticsReceipt) -> bool {
        self.version == actual.version && self.digest == actual.digest
    }

    pub(super) fn replacement(
        &self,
        actual: &NativeSemanticsReceipt,
    ) -> Result<String, NativeSemanticsError> {
        if !self.matches(actual) && actual.version <= self.version {
            return Err(NativeSemanticsError::VersionNotAdvanced {
                baseline: self.version.clone(),
                actual: actual.version.clone(),
            });
        }
        Ok(format!(
            "{VERSION_KEY} {}\n{DIGEST_KEY} {}\n",
            actual.version, actual.digest
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receipt(version: &str, output: &[u8]) -> NativeSemanticsReceipt {
        NativeSemanticsReceipt::builder()
            .version(version.parse().unwrap())
            .digest(InputIdentity::of_content(output))
            .fixtures(Vec::new())
            .build()
    }

    #[test]
    fn changed_output_requires_forward_assignment_and_exact_repeats_are_idempotent() {
        let original = receipt("1.0.0", b"original");
        let baseline = NativeSemanticsBaseline {
            version: original.version.clone(),
            digest: original.digest,
        };
        assert!(baseline.matches(&original));
        let encoded = baseline.replacement(&original).unwrap();
        assert_eq!(NativeSemanticsBaseline::parse(&encoded).unwrap(), baseline);
        for version in ["0.9.0", "1.0.0"] {
            assert!(matches!(
                baseline.replacement(&receipt(version, b"changed")),
                Err(NativeSemanticsError::VersionNotAdvanced { .. })
            ));
        }
        let next = receipt("1.0.1", b"changed");
        assert!(!baseline.matches(&next));
        assert!(
            NativeSemanticsBaseline::parse(&baseline.replacement(&next).unwrap())
                .unwrap()
                .matches(&next)
        );
    }

    #[test]
    fn missing_fields_name_the_absent_requirement() {
        assert!(matches!(
            NativeSemanticsBaseline::parse(""),
            Err(NativeSemanticsError::MissingField { field: VERSION_KEY })
        ));
        assert!(matches!(
            NativeSemanticsBaseline::parse("analysis-semantics-version 1.0.0"),
            Err(NativeSemanticsError::MissingField { field: DIGEST_KEY })
        ));
    }

    #[test]
    fn duplicate_fields_name_the_actual_occurrence_line() {
        assert!(matches!(
            NativeSemanticsBaseline::parse(
                "analysis-semantics-version 1.0.0\nanalysis-semantics-version 1.0.0"
            ),
            Err(NativeSemanticsError::DuplicateField {
                field: VERSION_KEY,
                line: 2
            })
        ));
        let digest = InputIdentity::of_content(b"output");
        assert!(matches!(
            NativeSemanticsBaseline::parse(&format!(
                "native-output-digest {digest}\nnative-output-digest {digest}"
            )),
            Err(NativeSemanticsError::DuplicateField {
                field: DIGEST_KEY,
                line: 2
            })
        ));
    }

    #[test]
    fn a_missing_delimiter_is_a_line_syntax_failure() {
        assert!(matches!(
            NativeSemanticsBaseline::parse("analysis-semantics-version"),
            Err(NativeSemanticsError::MissingDelimiter { line: 1 })
        ));
    }

    #[test]
    fn an_unknown_field_retains_its_name_and_line() {
        assert!(
            matches!(NativeSemanticsBaseline::parse("analysis-semantics-version 1.0.0\nunknown field"), Err(NativeSemanticsError::UnknownField { field, line: 2 }) if field == "unknown")
        );
    }

    #[test]
    fn invalid_version_and_digest_preserve_their_original_sources() {
        use std::error::Error;
        assert!(matches!(
            NativeSemanticsBaseline::parse("analysis-semantics-version bad"),
            Err(NativeSemanticsError::Version(_))
        ));
        assert!(matches!(
            NativeSemanticsBaseline::parse("native-output-digest bad"),
            Err(NativeSemanticsError::Digest(_))
        ));
        let version = NativeSemanticsBaseline::parse("analysis-semantics-version bad").unwrap_err();
        assert!(version.source().unwrap().is::<semver::Error>());
        let digest = NativeSemanticsBaseline::parse("native-output-digest bad").unwrap_err();
        assert!(
            digest
                .source()
                .unwrap()
                .is::<precision_binary_model::InputIdentityParseError>()
        );
    }
}
