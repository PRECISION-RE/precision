use super::{ConflictFileError, ConflictPath};
use crate::RecordFileError;
use crate::codec::{CanonicalLines, canonical_set, decode_record, encode_records};
use precision_claims::{ConflictAcknowledgement, ConflictId};
use precision_resource_bounds::ResourceBounds;

/// Immutable acknowledgements of one conflict, sorted by complete canonical record bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictFile {
    conflict: ConflictId,
    acknowledgements: Vec<ConflictAcknowledgement>,
}
impl ConflictFile {
    /// Canonical review set without dropping distinct evidence snapshots or reviewers.
    ///
    /// # Errors
    /// [`ConflictFileError::ForeignConflict`] for another conflict, or original canonical codec errors.
    pub fn new(
        conflict: ConflictId,
        acknowledgements: impl IntoIterator<Item = ConflictAcknowledgement>,
    ) -> Result<Self, ConflictFileError> {
        let mut checked = Vec::new();
        for review in acknowledgements {
            if review.conflict().id() != conflict {
                return Err(ConflictFileError::ForeignConflict {
                    line: 0,
                    expected: conflict,
                    found: review.conflict().id(),
                });
            }
            checked.push(review);
        }
        Ok(Self {
            conflict,
            acknowledgements: canonical_set(checked)
                .map_err(|source| RecordFileError::Record { line: 0, source })?,
        })
    }
    /// No review records; the canonical file is absent.
    #[must_use]
    pub const fn empty(conflict: ConflictId) -> Self {
        Self {
            conflict,
            acknowledgements: Vec::new(),
        }
    }
    /// Conflict identifier shared by every retained record.
    #[must_use]
    pub const fn conflict(&self) -> ConflictId {
        self.conflict
    }
    /// Canonical file identity in the project tree.
    #[must_use]
    pub const fn path(&self) -> ConflictPath {
        ConflictPath::for_conflict(self.conflict)
    }
    /// Original attributed review records in canonical order.
    #[must_use]
    pub fn acknowledgements(&self) -> &[ConflictAcknowledgement] {
        &self.acknowledgements
    }
    /// Whether the canonical file has no records and must be absent.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.acknowledgements.is_empty()
    }
    /// Canonical JSONL bytes, including each final line feed.
    ///
    /// # Errors
    /// Original canonical codec failure preserved by [`ConflictFileError`].
    pub fn to_bytes(&self) -> Result<Vec<u8>, ConflictFileError> {
        Ok(encode_records(&self.acknowledgements, None)?)
    }
    /// Canonical bytes admitted against configured reader-equivalent resource budgets.
    ///
    /// # Errors
    /// [`ConflictFileError::File`] retains the exceeded budget or original canonical codec failure.
    pub fn to_bytes_bounded(&self, bounds: &ResourceBounds) -> Result<Vec<u8>, ConflictFileError> {
        self.admit(bounds)?;
        Ok(encode_records(&self.acknowledgements, Some(bounds))?)
    }

    /// Admits every retained participant's complete dependency list.
    ///
    /// # Errors
    /// [`ConflictFileError::Claim`] with the original configured typed cause.
    pub fn admit(&self, bounds: &ResourceBounds) -> Result<(), ConflictFileError> {
        for (index, review) in self.acknowledgements.iter().enumerate() {
            Self::admit_review(review, index + 1, bounds)?;
        }
        Ok(())
    }

    fn admit_review(
        review: &ConflictAcknowledgement,
        line: usize,
        bounds: &ResourceBounds,
    ) -> Result<(), ConflictFileError> {
        for claim in review.claims() {
            claim
                .content()
                .admit_dependencies(bounds)
                .map_err(|source| ConflictFileError::Claim {
                    line,
                    claim: claim.id(),
                    source: Box::<precision_claims::ClaimError>::new(source.into()).into(),
                })?;
        }
        Ok(())
    }
    /// Bounded canonical records with exact identity and strict byte ordering.
    ///
    /// # Errors
    /// [`ConflictFileError`] naming framing, identity, ordering, codec or resource refusal.
    pub fn parse(
        conflict: ConflictId,
        bytes: &[u8],
        bounds: &ResourceBounds,
    ) -> Result<Self, ConflictFileError> {
        let mut acknowledgements = Vec::new();
        let mut previous: Option<&[u8]> = None;
        for line in CanonicalLines::new(bytes, bounds)? {
            let (number, line) = line?;
            let review: ConflictAcknowledgement =
                decode_record(line).map_err(|source| RecordFileError::Record {
                    line: number,
                    source,
                })?;
            Self::admit_review(&review, number, bounds)?;
            if review.conflict().id() != conflict {
                return Err(ConflictFileError::ForeignConflict {
                    line: number,
                    expected: conflict,
                    found: review.conflict().id(),
                });
            }
            if previous.is_some_and(|previous| previous >= line) {
                return Err(ConflictFileError::OutOfOrder { line: number });
            }
            previous = Some(line);
            acknowledgements.push(review);
        }
        Ok(Self {
            conflict,
            acknowledgements,
        })
    }
}
