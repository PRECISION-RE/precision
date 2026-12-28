use std::path::Path;

use serde::Deserialize;

use super::error::WaiverRegisterError;
use super::freshness_finding::FreshnessFinding;
use super::waiver::Waiver;

/// Register of the blocked upgrades the freshness gate accepts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WaiverRegister {
    waivers: Vec<Waiver>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegisterFile {
    #[serde(default)]
    waiver: Vec<Waiver>,
}

impl WaiverRegister {
    /// Register read from the file at `path`.
    ///
    /// # Errors
    ///
    /// [`WaiverRegisterError`] when the file cannot be read or is invalid.
    pub fn read(path: &Path) -> Result<Self, WaiverRegisterError> {
        let text = std::fs::read_to_string(path).map_err(|source| WaiverRegisterError::Read {
            path: path.to_owned(),
            source,
        })?;
        Self::parse(&text, path)
    }

    /// Register parsed from `text`, the content of the file at `path`.
    ///
    /// # Errors
    ///
    /// [`WaiverRegisterError::Malformed`] when `text` is not a register,
    /// [`WaiverRegisterError::EmptyReason`] when a waiver gives no reason,
    /// [`WaiverRegisterError::DuplicateWaiver`] when two waivers cover the same gap.
    pub fn parse(text: &str, path: &Path) -> Result<Self, WaiverRegisterError> {
        let file: RegisterFile =
            toml::from_str(text).map_err(|source| WaiverRegisterError::Malformed {
                path: path.to_owned(),
                source,
            })?;
        for (index, waiver) in file.waiver.iter().enumerate() {
            if waiver.reason.trim().is_empty() {
                return Err(WaiverRegisterError::EmptyReason {
                    crate_name: waiver.crate_name.clone(),
                    in_use: waiver.in_use.clone(),
                    newer: waiver.newer.clone(),
                });
            }
            let duplicated = file.waiver.iter().take(index).any(|earlier| {
                earlier.crate_name == waiver.crate_name
                    && earlier.in_use == waiver.in_use
                    && earlier.newer == waiver.newer
            });
            if duplicated {
                return Err(WaiverRegisterError::DuplicateWaiver {
                    crate_name: waiver.crate_name.clone(),
                    in_use: waiver.in_use.clone(),
                    newer: waiver.newer.clone(),
                });
            }
        }
        Ok(Self {
            waivers: file.waiver,
        })
    }

    /// Waivers in file order.
    #[must_use]
    pub fn waivers(&self) -> &[Waiver] {
        &self.waivers
    }

    /// Position and content of the waiver that covers `finding`.
    #[must_use]
    pub fn covering(&self, finding: &FreshnessFinding) -> Option<(usize, &Waiver)> {
        self.waivers
            .iter()
            .enumerate()
            .find(|(_, waiver)| waiver.covers(finding))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use semver::Version;

    use super::{WaiverRegister, WaiverRegisterError};
    use crate::deps_fresh::{FindingCause, FreshnessFinding};

    const REGISTER: &str = r#"
[[waiver]]
crate = "buffa"
in_use = "0.9.2"
newer = "0.9.3"
reason = "lockstep with the validator generator"
"#;

    fn finding(crate_name: &str, in_use: &str, newest: &str) -> FreshnessFinding {
        FreshnessFinding {
            crate_name: crate_name.to_owned(),
            in_use: Version::parse(in_use).unwrap(),
            newest: Version::parse(newest).unwrap(),
            cause: FindingCause::HeldBack {
                blockers: Vec::new(),
            },
        }
    }

    #[test]
    fn a_waiver_covers_exactly_the_gap_it_names() {
        let register = WaiverRegister::parse(REGISTER, Path::new("waivers.toml")).unwrap();
        let covered = register.covering(&finding("buffa", "0.9.2", "0.9.3"));
        assert_eq!(covered.map(|(position, _)| position), Some(0));
        assert!(
            register
                .covering(&finding("buffa", "0.9.2", "0.9.4"))
                .is_none()
        );
        assert!(
            register
                .covering(&finding("buffa", "0.9.1", "0.9.3"))
                .is_none()
        );
        assert!(
            register
                .covering(&finding("other", "0.9.2", "0.9.3"))
                .is_none()
        );
    }

    #[test]
    fn a_register_without_any_waiver_is_empty() {
        let register = WaiverRegister::parse("# no waiver\n", Path::new("waivers.toml")).unwrap();
        assert_eq!(register.waivers(), []);
    }

    #[test]
    fn a_waiver_without_a_reason_is_refused() {
        let text = REGISTER.replace("lockstep with the validator generator", "  ");
        assert!(matches!(
            WaiverRegister::parse(&text, Path::new("waivers.toml")),
            Err(WaiverRegisterError::EmptyReason { .. })
        ));
    }

    #[test]
    fn two_waivers_for_one_gap_are_refused() {
        let text = format!("{REGISTER}{REGISTER}");
        assert!(matches!(
            WaiverRegister::parse(&text, Path::new("waivers.toml")),
            Err(WaiverRegisterError::DuplicateWaiver { .. })
        ));
    }

    #[test]
    fn an_unknown_key_is_refused() {
        let text = format!("{REGISTER}comment = \"extra\"\n");
        assert!(matches!(
            WaiverRegister::parse(&text, Path::new("waivers.toml")),
            Err(WaiverRegisterError::Malformed { .. })
        ));
    }

    #[test]
    fn a_missing_file_is_reported_with_its_path() {
        let error = WaiverRegister::read(Path::new("no-such-directory/waivers.toml")).unwrap_err();
        assert!(matches!(error, WaiverRegisterError::Read { .. }));
    }
}
