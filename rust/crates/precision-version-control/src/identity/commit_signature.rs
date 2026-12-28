use serde::{Deserialize, Serialize};

use super::{CommitIdentity, CommitTime};

/// Git author or committer identity with its original timestamp.
#[derive(Debug, Clone, PartialEq, Eq, Hash, bon::Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommitSignature {
    identity: CommitIdentity,
    time: CommitTime,
}

impl CommitSignature {
    /// Validated name and email address.
    #[must_use]
    pub const fn identity(&self) -> &CommitIdentity {
        &self.identity
    }

    /// Original commit time and timezone offset.
    #[must_use]
    pub const fn time(&self) -> CommitTime {
        self.time
    }
}

#[cfg(test)]
mod tests {
    use super::{CommitIdentity, CommitSignature, CommitTime};

    #[test]
    fn signatures_retain_complete_identity_time_and_timezone() {
        let identity = CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap();
        let time = CommitTime::builder()
            .seconds_since_unix_epoch(-1)
            .offset_seconds(19800)
            .build();
        let signature = CommitSignature::builder()
            .identity(identity.clone())
            .time(time)
            .build();
        assert_eq!(signature.identity(), &identity);
        assert_eq!(signature.time(), time);
        let encoded = serde_json::to_vec(&signature).unwrap();
        assert_eq!(
            serde_json::from_slice::<CommitSignature>(&encoded).unwrap(),
            signature
        );
    }

    #[test]
    fn signature_decoding_keeps_identity_validation_at_its_owner() {
        let encoded = r#"{"identity":{"name":"Ada","email":""},"time":{"seconds_since_unix_epoch":"0","offset_seconds":0}}"#;
        assert!(serde_json::from_str::<CommitSignature>(encoded).is_err());
    }
}
