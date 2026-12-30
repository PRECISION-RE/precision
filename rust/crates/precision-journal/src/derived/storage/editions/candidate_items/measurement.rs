use precision_claims::{Element, NamespaceId};
use precision_decimal_integer::MAX_SAFE_JSON_INTEGER;
use precision_project_format::{CountSink, EmissionError, EmissionMode};
use precision_wire_model::WireValue;
use std::ops::ControlFlow;

use super::super::super::emission::{CanonicalEmissionError, emit};
use super::super::index_key::{EditionIndexKeyError, INDEX_SUFFIX_BYTES, element_shape};
use super::super::location::EDITION_KEY_BYTES;
use super::CandidateItemsError;
use crate::JournalError;
use crate::derived::accounting::add;
use crate::derived::storage::RowKind;
use crate::derived::storage::kind_counts::KindCounts;
use crate::derived::storage::namespace_measures::NamespaceMeasures;
use crate::derived::storage::namespace_rows::RowsDigest;

/// Fixed accumulators for ordered logical rows and actual edition-keyed physical lengths.
pub(super) struct CandidateMeasurement {
    namespace: NamespaceId,
    counts: KindCounts,
    bytes: u64,
    memory: u64,
    digest: RowsDigest,
}

impl CandidateMeasurement {
    pub(super) fn new(namespace: NamespaceId) -> Self {
        Self {
            namespace,
            counts: KindCounts::default(),
            bytes: 0,
            memory: 0,
            digest: RowsDigest::new(),
        }
    }

    pub(super) fn add_value<V: WireValue + ?Sized>(
        &mut self,
        kind: RowKind,
        suffix: &[u8],
        value: &V,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<()>, CandidateItemsError> {
        let mut count = CountSink::default();
        if emit(value, EmissionMode::Record, &mut count, checkpoint)
            .map_err(CanonicalEmissionError::into_journal)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let length = count.count();
        self.digest.begin_row_parts(
            &[self.namespace.identity().digest(), &[kind.tag()], suffix],
            length,
        );
        if emit(value, EmissionMode::Record, &mut self.digest, checkpoint)
            .map_err(CanonicalEmissionError::into_journal)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let key_bytes = add(EDITION_KEY_BYTES as u64, size_of::<u8>() as u64)
            .and_then(|prefix| add(prefix, suffix.len() as u64))
            .map_err(JournalError::from)?;
        self.bytes = add(
            self.bytes,
            add(key_bytes, length).map_err(JournalError::from)?,
        )
        .map_err(JournalError::from)?;
        self.memory = add(self.memory, length).map_err(JournalError::from)?;
        let counter = self.counts.counter_mut(kind);
        *counter = add(*counter, 1).map_err(JournalError::from)?;
        Ok(ControlFlow::Continue(()))
    }

    pub(super) fn add_ordinals<V: WireValue>(
        &mut self,
        kind: RowKind,
        values: &[V],
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<()>, CandidateItemsError> {
        for (index, value) in values.iter().enumerate() {
            let ordinal = u64::try_from(index)
                .map_err(|source| CandidateItemsError::Ordinal { index, source })?;
            if self
                .add_value(kind, &ordinal.to_be_bytes(), value, checkpoint)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    pub(super) fn add_indexes(
        &mut self,
        element: &Element,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<()>, CandidateItemsError> {
        let mut count = CountSink::default();
        if emit(element, EmissionMode::Identity, &mut count, checkpoint)
            .map_err(CanonicalEmissionError::into_journal)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let declared = u32::try_from(count.count()).map_err(|source| {
            EditionIndexKeyError::EncodingLength {
                count: count.count(),
                source,
            }
        })?;
        let (_, element_bytes) = element_shape(declared)?;
        self.bytes = add(self.bytes, INDEX_SUFFIX_BYTES as u64)
            .and_then(|bytes| add(bytes, element_bytes as u64))
            .map_err(JournalError::from)?;
        Ok(ControlFlow::Continue(()))
    }

    /// Bounds all numeric measures before either publication path constructs a header.
    ///
    /// Each row contributes a nonempty key, and the total also includes every value and both indexes.
    /// The total therefore bounds each row count and the combined length of the values.
    ///
    /// # Errors
    /// Returns the canonical integer refusal if the measured total cannot be a safe JSON number.
    pub(super) fn finish(
        self,
        held: &super::super::namespace_candidate::NamespaceCandidate<'_>,
    ) -> Result<NamespaceMeasures, CandidateItemsError> {
        if i128::from(self.bytes) > MAX_SAFE_JSON_INTEGER {
            return Err(JournalError::Emission(EmissionError::UnsafeInteger {
                negative: false,
                magnitude: self.bytes,
            })
            .into());
        }
        Ok(NamespaceMeasures {
            counts: self.counts,
            bytes: self.bytes,
            memory: self.memory,
            content_digest: self.digest.finish(),
            mapping_present: held.qualification.is_some(),
            evidence_present: held.evidence.is_some(),
            read_revision_present: held.read_revision.is_some(),
        })
    }
}

#[cfg(test)]
mod tests;
