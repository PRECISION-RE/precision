use std::fmt;

use serde::{Deserialize, Serialize};

use super::revision_id_error::RevisionIdError;
use crate::constants::{SHA1_HEX_DIGITS, SHA256_HEX_DIGITS};

/// Name of a revision: the lowercase hexadecimal object name of a commit.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RevisionId(String);

impl RevisionId {
    /// The revision named `text`.
    ///
    /// # Errors
    ///
    /// [`RevisionIdError`] when `text` is not 40 or 64 lowercase hexadecimal digits.
    pub fn new(text: impl Into<String>) -> Result<Self, RevisionIdError> {
        let text = text.into();
        let well_formed = (text.len() == SHA1_HEX_DIGITS || text.len() == SHA256_HEX_DIGITS)
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        if well_formed {
            Ok(Self(text))
        } else {
            Err(RevisionIdError::new(text))
        }
    }

    /// The object name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RevisionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for RevisionId {
    type Error = RevisionIdError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(text)
    }
}

impl From<RevisionId> for String {
    fn from(revision: RevisionId) -> Self {
        revision.0
    }
}

#[cfg(test)]
mod tests {
    use super::RevisionId;

    #[test]
    fn forty_and_sixty_four_lowercase_hexadecimal_digits_are_accepted() {
        assert!(RevisionId::new("a".repeat(40)).is_ok());
        assert!(RevisionId::new("0123456789abcdef".repeat(4)).is_ok());
    }

    #[test]
    fn other_lengths_uppercase_and_non_hexadecimal_text_are_refused() {
        for text in [
            String::new(),
            "a".repeat(39),
            "a".repeat(41),
            "A".repeat(40),
            "g".repeat(40),
            "a".repeat(63),
        ] {
            assert!(RevisionId::new(text.clone()).is_err(), "{text}");
        }
    }

    #[test]
    fn persisted_revisions_retain_the_complete_checked_object_name() {
        for text in ["ab".repeat(20), "cd".repeat(32)] {
            let revision = RevisionId::new(text.clone()).unwrap();
            let encoded = serde_json::to_vec(&revision).unwrap();
            assert_eq!(encoded, format!("\"{text}\"").as_bytes());
            assert_eq!(
                serde_json::from_slice::<RevisionId>(&encoded).unwrap(),
                revision
            );
        }
    }

    #[test]
    fn persisted_revisions_cannot_bypass_the_object_name_validator() {
        for text in [
            String::new(),
            "A".repeat(40),
            "a".repeat(39),
            "g".repeat(64),
        ] {
            let encoded = serde_json::to_vec(&text).unwrap();
            assert!(
                serde_json::from_slice::<RevisionId>(&encoded).is_err(),
                "{text}"
            );
        }
        for encoded in [b"null".as_slice(), b"42", b"{}"] {
            assert!(serde_json::from_slice::<RevisionId>(encoded).is_err());
        }
    }
}
