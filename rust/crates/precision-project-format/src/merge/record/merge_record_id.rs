use std::{fmt, str::FromStr};

use precision_binary_model::InputIdentity;
use serde::{Deserialize, Serialize};

use super::{MergeEvidence, MergeRecordIdParseError};
use crate::constants::MERGE_RECORD_ID_DOMAIN;
use crate::{RecordError, encode_record};

/// Domain-separated digest of exact side-free merge evidence, excluding provenance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct MergeRecordId(InputIdentity);

impl MergeRecordId {
    pub(super) fn of_evidence(evidence: &MergeEvidence) -> Result<Self, RecordError> {
        let canonical = encode_record(&(evidence.path(), evidence))?;
        let mut framed = Vec::with_capacity(MERGE_RECORD_ID_DOMAIN.len() + canonical.len());
        framed.extend_from_slice(MERGE_RECORD_ID_DOMAIN);
        framed.extend_from_slice(&canonical);
        Ok(Self(InputIdentity::of_content(&framed)))
    }
}

impl fmt::Display for MergeRecordId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl FromStr for MergeRecordId {
    type Err = MergeRecordIdParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse()
            .map(Self)
            .map_err(MergeRecordIdParseError::Digest)
    }
}

impl TryFrom<String> for MergeRecordId {
    type Error = MergeRecordIdParseError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<MergeRecordId> for String {
    fn from(identity: MergeRecordId) -> Self {
        identity.to_string()
    }
}
