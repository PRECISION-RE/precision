use std::collections::BTreeMap;

use precision_claims::{Claim, ClaimId, ClaimStatus, Element};
use precision_resource_bounds::ResourceBounds;

use super::entity_line::EntityLine;
use super::entity_record_probe::is_merge_record;
use super::error::EntityFileError;
use crate::codec::{CanonicalLines, decode_record, encode_records};
use crate::layout::EntityPath;
use crate::merge::canonical_records;
use crate::{MergeRecord, MergeRecordId};

/// Claims and merge evidence about one element, with each family sorted by its own identity.
///
/// Retracted claims stay in the file; arbitration and merging never delete a claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntityFile {
    element: Element,
    claims: Vec<Claim>,
    records: Vec<MergeRecord>,
}

#[bon::bon]
impl EntityFile {
    /// File of claims and merge records about one element.
    ///
    /// The claims are sorted by identifier. A claim offered twice is kept once, retracted if either copy is.
    ///
    /// # Errors
    ///
    /// Foreign claim or merge subjects and invalid merge evidence remain typed.
    #[builder]
    pub fn new(
        element: Element,
        claims: impl IntoIterator<Item = Claim>,
        #[builder(default)] records: Vec<MergeRecord>,
    ) -> Result<Self, EntityFileError> {
        let mut by_id: BTreeMap<ClaimId, Claim> = BTreeMap::new();
        for claim in claims {
            if claim.content().element() != element {
                return Err(EntityFileError::ForeignElement {
                    line: 0,
                    claim: claim.id(),
                });
            }
            match by_id.get(&claim.id()) {
                Some(kept) if kept.status() == ClaimStatus::Retracted => {}
                Some(kept) if kept.content() != claim.content() => {
                    return Err(EntityFileError::ConflictingClaim {
                        line: 0,
                        claim: claim.id(),
                    });
                }
                _ => {
                    by_id.insert(claim.id(), claim);
                }
            }
        }
        let records =
            canonical_records(records).map_err(|source| EntityFileError::MergeRecord {
                line: 0,
                source: Box::new(source).into(),
            })?;
        for record in &records {
            Self::check_record_carrier(element, record, 0)?;
        }
        Ok(Self {
            element,
            claims: by_id.into_values().collect(),
            records,
        })
    }

    /// File of `element` without claims or merge records.
    #[must_use]
    pub const fn empty(element: Element) -> Self {
        Self {
            element,
            claims: Vec::new(),
            records: Vec::new(),
        }
    }

    /// Element the claims are about.
    #[must_use]
    pub const fn element(&self) -> Element {
        self.element
    }

    /// Path of the file in the tree.
    #[must_use]
    pub const fn path(&self) -> EntityPath {
        EntityPath::for_element(self.element)
    }

    /// The claims, sorted by identifier.
    #[must_use]
    pub fn claims(&self) -> &[Claim] {
        &self.claims
    }

    /// Merge records after the claim section, sorted by semantic identity.
    #[must_use]
    pub fn records(&self) -> &[MergeRecord] {
        &self.records
    }

    /// Whether neither claims nor merge records require the file to exist.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.claims.is_empty() && self.records.is_empty()
    }

    /// The claim with identifier `id`.
    #[must_use]
    pub fn get(&self, id: &ClaimId) -> Option<&Claim> {
        self.claims
            .binary_search_by(|claim| claim.id().cmp(id))
            .ok()
            .and_then(|index| self.claims.get(index))
    }

    /// Canonical claim lines followed by merge lines; empty without either family.
    ///
    /// # Errors
    ///
    /// [`EntityFileError::Record`] when a record cannot be written as canonical JSON.
    pub fn to_bytes(&self) -> Result<Vec<u8>, EntityFileError> {
        self.encoded(None)
    }

    /// Canonical bytes admitted against the same file, record and count bounds as parsing.
    ///
    /// # Errors
    /// [`EntityFileError::Bound`] when a resource limit is exceeded, and canonical record errors.
    pub fn to_bytes_bounded(&self, bounds: &ResourceBounds) -> Result<Vec<u8>, EntityFileError> {
        self.admit(bounds)?;
        self.encoded(Some(bounds))
    }

    /// Admits complete claim dependencies and every merge record under the effective policy.
    ///
    /// # Errors
    /// [`EntityFileError::Claim`] retaining the exact claim and configured typed cause.
    pub fn admit(&self, bounds: &ResourceBounds) -> Result<(), EntityFileError> {
        for (index, claim) in self.claims.iter().enumerate() {
            Self::admit_claim(claim, index + 1, bounds)?;
        }
        for (index, record) in self.records.iter().enumerate() {
            record
                .to_bytes_bounded(bounds)
                .map_err(|source| EntityFileError::MergeRecord {
                    line: self.claims.len() + index + 1,
                    source: Box::new(source).into(),
                })?;
        }
        Ok(())
    }

    fn admit_claim(
        claim: &Claim,
        line: usize,
        bounds: &ResourceBounds,
    ) -> Result<(), EntityFileError> {
        claim
            .content()
            .admit_dependencies(bounds)
            .map_err(|source| EntityFileError::Claim {
                line,
                claim: claim.id(),
                source: Box::<precision_claims::ClaimError>::new(source.into()).into(),
            })
    }

    fn encoded(&self, bounds: Option<&ResourceBounds>) -> Result<Vec<u8>, EntityFileError> {
        let lines: Vec<_> = self
            .claims
            .iter()
            .map(EntityLine::Claim)
            .chain(self.records.iter().map(EntityLine::Merge))
            .collect();
        Ok(encode_records(&lines, bounds)?)
    }

    /// Reads the file of `element` from `bytes`, refusing anything the codec would not have written.
    ///
    /// # Errors
    ///
    /// [`EntityFileError`] names the first invalid line, foreign subject, ordering defect or exceeded bound.
    pub fn parse(
        element: Element,
        bytes: &[u8],
        bounds: &ResourceBounds,
    ) -> Result<Self, EntityFileError> {
        let mut claims: Vec<Claim> = Vec::new();
        let mut records = Vec::new();
        let mut previous_record = None;
        for line in CanonicalLines::new(bytes, bounds)? {
            let (number, line) = line?;
            if is_merge_record(line).map_err(|source| EntityFileError::Record {
                line: number,
                source,
            })? {
                let record = MergeRecord::parse(line, bounds).map_err(|source| {
                    EntityFileError::MergeRecord {
                        line: number,
                        source: Box::new(source).into(),
                    }
                })?;
                let identity = Self::check_record_carrier(element, &record, number)?;
                if previous_record.is_some_and(|previous| previous >= identity) {
                    return Err(EntityFileError::MergeRecordOutOfOrder {
                        line: number,
                        record: identity,
                    });
                }
                previous_record = Some(identity);
                records.push(record);
                continue;
            }
            let claim: Claim = decode_record(line).map_err(|source| EntityFileError::Record {
                line: number,
                source,
            })?;
            if previous_record.is_some() {
                return Err(EntityFileError::ClaimAfterMergeRecord {
                    line: number,
                    claim: claim.id(),
                });
            }
            Self::admit_claim(&claim, number, bounds)?;
            if claim.content().element() != element {
                return Err(EntityFileError::ForeignElement {
                    line: number,
                    claim: claim.id(),
                });
            }
            if claims
                .last()
                .is_some_and(|previous| previous.id() >= claim.id())
            {
                return Err(EntityFileError::OutOfOrder {
                    line: number,
                    claim: claim.id(),
                });
            }
            claims.push(claim);
        }
        Ok(Self {
            element,
            claims,
            records,
        })
    }

    fn check_record_carrier(
        element: Element,
        record: &MergeRecord,
        line: usize,
    ) -> Result<MergeRecordId, EntityFileError> {
        let identity = record
            .identity()
            .map_err(|source| EntityFileError::Record { line, source })?;
        let found = record.evidence().element();
        if found != Some(element) {
            return Err(EntityFileError::ForeignMergeRecord {
                line,
                record: identity,
                found,
            });
        }
        Ok(identity)
    }
}
