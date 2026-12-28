use super::{
    ConflictReviewRevisionParseError, examined_term::ExaminedTerm, review_evidence::ReviewEvidence,
};
use crate::constants::CONFLICT_REVIEW_REVISION_DOMAIN;
use crate::{RecordError, encode_record};
use precision_binary_model::InputIdentity;
use precision_claims::{Claim, Conflict, ConflictAcknowledgement, ExaminedAnalysis, KindPolicy};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt, str::FromStr};

/// Canonical digest of exact conflict evidence, applicable policy and ordered original claims.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ConflictReviewRevision(InputIdentity);
impl ConflictReviewRevision {
    /// Fingerprints the complete reviewed evidence, excluding reviewer identity.
    ///
    /// Claims retain their conflict participant order, complete values and original provenance.
    ///
    /// # Errors
    /// [`RecordError::Encode`] when evidence cannot be canonically encoded.
    pub fn of_evidence(
        conflict: &Conflict,
        policy: &KindPolicy,
        claims: &[Claim],
    ) -> Result<Self, RecordError> {
        Self::of_analysis_evidence(conflict, policy, claims, None)
    }

    /// Complete semantic review evidence, with the inline examined namespaces as legacy terms.
    /// The examined current view stamp is retained separately from this evidence identity.
    ///
    /// # Errors
    /// [`RecordError::Encode`] when evidence cannot be canonically encoded.
    pub fn of_analysis_evidence(
        conflict: &Conflict,
        policy: &KindPolicy,
        claims: &[Claim],
        analysis: Option<&ExaminedAnalysis>,
    ) -> Result<Self, RecordError> {
        let terms = analysis
            .map(|examined| {
                examined
                    .namespaces
                    .iter()
                    .map(ExaminedTerm::of_entry)
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?
            .unwrap_or_default();
        Self::of_examined_terms(conflict, policy, claims, terms)
    }

    /// Review evidence whose examined namespaces are given as terms.
    ///
    /// Identical terms enter once and the order of the terms never matters.
    ///
    /// # Errors
    /// [`RecordError::Encode`] when evidence cannot be canonically encoded.
    pub fn of_examined_terms(
        conflict: &Conflict,
        policy: &KindPolicy,
        claims: &[Claim],
        examined: impl IntoIterator<Item = ExaminedTerm>,
    ) -> Result<Self, RecordError> {
        let terms: BTreeSet<ExaminedTerm> = examined.into_iter().collect();
        let evidence = ReviewEvidence::builder()
            .conflict(conflict)
            .policy(policy)
            .claims(claims)
            .examined(&terms)
            .build();
        let canonical = encode_record(&evidence)?;
        let mut framed =
            Vec::with_capacity(CONFLICT_REVIEW_REVISION_DOMAIN.len() + canonical.len());
        framed.extend_from_slice(CONFLICT_REVIEW_REVISION_DOMAIN);
        framed.extend_from_slice(&canonical);
        Ok(Self(InputIdentity::of_content(&framed)))
    }
    /// Fingerprints the original evidence retained in an admitted acknowledgement.
    ///
    /// # Errors
    /// [`RecordError::Encode`] when evidence cannot be canonically encoded.
    pub fn of_acknowledgement(review: &ConflictAcknowledgement) -> Result<Self, RecordError> {
        Self::of_analysis_evidence(
            review.conflict(),
            review.policy(),
            review.claims(),
            review.analysis(),
        )
    }
}
impl fmt::Display for ConflictReviewRevision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}
impl FromStr for ConflictReviewRevision {
    type Err = ConflictReviewRevisionParseError;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse()
            .map(Self)
            .map_err(ConflictReviewRevisionParseError::Digest)
    }
}
impl TryFrom<String> for ConflictReviewRevision {
    type Error = ConflictReviewRevisionParseError;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}
impl From<ConflictReviewRevision> for String {
    fn from(revision: ConflictReviewRevision) -> Self {
        revision.to_string()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;
    #[test]
    fn revision_parsing_preserves_strict_digest_refusals_and_round_trips() {
        let text = "ab".repeat(32);
        let revision: ConflictReviewRevision = text.parse().unwrap();
        assert_eq!(revision.to_string(), text);
        assert_eq!(
            serde_json::from_str::<ConflictReviewRevision>(
                &serde_json::to_string(&revision).unwrap()
            )
            .unwrap(),
            revision
        );
        for invalid in [
            String::new(),
            "ab".repeat(31),
            "AB".repeat(32),
            "gg".repeat(32),
        ] {
            let error = invalid.parse::<ConflictReviewRevision>().unwrap_err();
            assert!(
                error
                    .source()
                    .unwrap()
                    .downcast_ref::<precision_binary_model::InputIdentityParseError>()
                    .is_some()
            );
            assert!(
                serde_json::from_str::<ConflictReviewRevision>(
                    &serde_json::to_string(&invalid).unwrap()
                )
                .is_err()
            );
        }
    }
}
