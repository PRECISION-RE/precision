use super::commit_identity_error::CommitIdentityError;
use super::commit_identity_wire::CommitIdentityWire;
use serde::{Deserialize, Serialize};

/// The name and the email address a commit is written under.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "CommitIdentityWire")]
pub struct CommitIdentity {
    name: String,
    email: String,
}

impl TryFrom<CommitIdentityWire> for CommitIdentity {
    type Error = CommitIdentityError;

    fn try_from(wire: CommitIdentityWire) -> Result<Self, Self::Error> {
        Self::new(wire.name, wire.email)
    }
}

impl CommitIdentity {
    /// The identity `name` with the address `email`.
    ///
    /// # Errors
    ///
    /// [`CommitIdentityError`] when either part is empty or holds a line break or an angle bracket.
    pub fn new(
        name: impl Into<String>,
        email: impl Into<String>,
    ) -> Result<Self, CommitIdentityError> {
        let (name, email) = (name.into(), email.into());
        let refused =
            |text: &str| text.trim().is_empty() || text.contains(['\n', '\r', '<', '>', '\0']);
        if refused(&name) || refused(&email) {
            Err(CommitIdentityError)
        } else {
            Ok(Self { name, email })
        }
    }

    /// The name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The email address.
    #[must_use]
    pub fn email(&self) -> &str {
        &self.email
    }
}

#[cfg(test)]
mod tests {
    use super::CommitIdentity;

    #[test]
    fn a_name_and_an_address_are_kept() {
        let identity = CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap();
        assert_eq!(identity.name(), "Ada Lovelace");
        assert_eq!(identity.email(), "ada@example.test");
    }

    #[test]
    fn empty_parts_and_forbidden_characters_are_refused() {
        for (name, email) in [
            ("", "a@b.test"),
            ("  ", "a@b.test"),
            ("Ada", ""),
            ("Ada\nLovelace", "a@b.test"),
            ("Ada <x>", "a@b.test"),
            ("Ada", "a@b.test>"),
        ] {
            assert!(
                CommitIdentity::new(name, email).is_err(),
                "{name:?} {email:?}"
            );
        }
    }

    #[test]
    fn persisted_commit_identities_retain_both_validated_fields() {
        let identity = CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap();
        let encoded = serde_json::to_vec(&identity).unwrap();
        assert_eq!(
            serde_json::from_slice::<CommitIdentity>(&encoded).unwrap(),
            identity
        );
        assert_eq!(
            serde_json::to_value(identity).unwrap(),
            serde_json::json!({"name": "Ada Lovelace", "email": "ada@example.test"})
        );
    }

    #[test]
    fn persisted_commit_identities_reject_invalid_and_unknown_fields() {
        for encoded in [
            r#"{"name":"","email":"ada@example.test"}"#,
            r#"{"name":"Ada","email":""}"#,
            r#"{"name":"Ada\nLovelace","email":"ada@example.test"}"#,
            r#"{"name":"Ada","email":"a>b"}"#,
            r#"{"name":"Ada","email":"ada@example.test","role":"owner"}"#,
            r#"{"name":"Ada","name":"Other","email":"ada@example.test"}"#,
            r#"{"name":"Ada"}"#,
        ] {
            assert!(
                serde_json::from_str::<CommitIdentity>(encoded).is_err(),
                "{encoded}"
            );
        }
    }
}
