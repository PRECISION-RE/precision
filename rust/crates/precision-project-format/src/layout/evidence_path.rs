use precision_binary_model::InputIdentity;
use precision_claims::EvidenceAddress;

use super::EvidencePathError;
use crate::constants::{
    EVIDENCE_DIRECTORY, EVIDENCE_SHARD_CHARS, JSON_LINES_FILE_EXTENSION, PATH_SEPARATOR,
    PROJECT_DIRECTORY,
};

/// Content-addressed evidence file, named by the digest of its stored bytes.
///
/// The path is `precision/evidence/<shard>/<shard>/<address>.jsonl`, sharded by the leading characters of the
/// address, so one address has one path and the path proves the bytes it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EvidencePath(EvidenceAddress);

impl EvidencePath {
    /// Evidence file of one stored-byte address.
    #[must_use]
    pub const fn for_address(address: EvidenceAddress) -> Self {
        Self(address)
    }

    /// Stored-byte address the file is named by.
    #[must_use]
    pub const fn address(&self) -> EvidenceAddress {
        self.0
    }

    /// Project-relative path, components joined by `/`.
    #[must_use]
    pub fn relative_path(&self) -> String {
        let spelled = self.0.identity().to_string();
        let (first, rest) = spelled.split_at(EVIDENCE_SHARD_CHARS);
        let (second, _) = rest.split_at(EVIDENCE_SHARD_CHARS);
        format!(
            "{PROJECT_DIRECTORY}{PATH_SEPARATOR}{EVIDENCE_DIRECTORY}{PATH_SEPARATOR}{first}{PATH_SEPARATOR}{second}{PATH_SEPARATOR}{spelled}.{JSON_LINES_FILE_EXTENSION}"
        )
    }

    /// Admits only the canonical project-relative spelling of an evidence file path.
    ///
    /// # Errors
    /// [`EvidencePathError`] naming the refused component.
    pub fn parse(relative: &str) -> Result<Self, EvidencePathError> {
        let not_evidence = || EvidencePathError::NotAnEvidencePath {
            path: relative.to_owned(),
        };
        let components: Vec<&str> = relative.split(PATH_SEPARATOR).collect();
        let &[project, directory, first, second, file] = components.as_slice() else {
            return Err(not_evidence());
        };
        if project != PROJECT_DIRECTORY || directory != EVIDENCE_DIRECTORY {
            return Err(not_evidence());
        }
        let extension = format!(".{JSON_LINES_FILE_EXTENSION}");
        let spelled = file.strip_suffix(extension.as_str()).ok_or_else(|| {
            EvidencePathError::FileExtension {
                component: file.to_owned(),
            }
        })?;
        let identity: InputIdentity =
            spelled
                .parse()
                .map_err(|source| EvidencePathError::Address {
                    component: file.to_owned(),
                    source,
                })?;
        let canonical = identity.to_string();
        let (expected_first, rest) = canonical.split_at(EVIDENCE_SHARD_CHARS);
        let (expected_second, _) = rest.split_at(EVIDENCE_SHARD_CHARS);
        if first != expected_first || second != expected_second {
            return Err(EvidencePathError::Shard {
                component: format!("{first}{PATH_SEPARATOR}{second}"),
            });
        }
        Ok(Self(EvidenceAddress::new(identity)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(content: &[u8]) -> EvidenceAddress {
        EvidenceAddress::new(InputIdentity::of_content(content))
    }

    #[test]
    fn a_path_is_sharded_by_the_leading_characters_and_parses_back() {
        let path = EvidencePath::for_address(address(b"evidence chunk"));
        let relative = path.relative_path();
        let spelled = path.address().identity().to_string();
        assert_eq!(
            relative,
            format!(
                "precision/evidence/{}/{}/{spelled}.jsonl",
                &spelled[..2],
                &spelled[2..4]
            )
        );
        assert_eq!(EvidencePath::parse(&relative).unwrap(), path);
    }

    #[test]
    fn any_other_evidence_spelling_is_refused() {
        let spelled = address(b"evidence chunk").identity().to_string();
        let (first, second) = (&spelled[..2], &spelled[2..4]);
        let wrong_shard = if first == "00" { "11" } else { "00" };
        for relative in [
            format!("precision/evidence/{first}/{second}/{spelled}.json"),
            format!(
                "precision/evidence/{first}/{second}/{}.jsonl",
                &spelled[..63]
            ),
            format!("precision/evidence/{wrong_shard}/{second}/{spelled}.jsonl"),
            format!("precision/evidence/{first}/{second}/extra/{spelled}.jsonl"),
            format!(
                "precision/evidence/{first}/{second}/{}.jsonl",
                spelled.to_uppercase()
            ),
            format!("precision/conflicts/{first}/{second}/{spelled}.jsonl"),
            format!("precision/evidence/../{spelled}.jsonl"),
        ] {
            assert!(
                EvidencePath::parse(&relative).is_err(),
                "accepted {relative}"
            );
        }
    }
}
