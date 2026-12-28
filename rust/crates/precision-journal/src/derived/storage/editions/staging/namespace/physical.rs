use precision_project_format::EmissionMode;
use precision_resource_bounds::ResourceAdmission;

use super::PreparedNamespace;
use crate::derived::accounting::{RowDiff, add};
use crate::derived::storage::editions::PhysicalChanges;
use crate::derived::storage::editions::location::EDITION_KEY_BYTES;
use crate::derived::storage::emission::length;
use crate::{DerivedError, JournalError};

impl<A> PreparedNamespace<'_, '_, '_, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Complete fresh source figures before any item, index, attestation or envelope insertion.
    pub(in crate::derived::storage::editions) fn physical_changes(
        &self,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), PhysicalChanges>, JournalError> {
        let measures = self.measures();
        let counts = measures.counts;
        let mut written = 1;
        for count in [
            counts.claims,
            counts.reads,
            counts.references,
            counts.return_reads,
            counts.return_queries,
            counts.refusals,
            counts.claims,
            counts.claims,
        ] {
            written = add(written, count)?;
        }
        let ControlFlow::Continue(envelope) = length(
            self.production.value(),
            EmissionMode::Record,
            self.memory,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let attestation = match self.attestation {
            Some(value) => {
                let ControlFlow::Continue(length) =
                    length(value, EmissionMode::Identity, self.memory, checkpoint)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                RowDiff {
                    written: 1,
                    added: add(EDITION_KEY_BYTES as u64, length)?,
                    ..RowDiff::default()
                }
            }
            None => RowDiff::default(),
        };
        let rows = RowDiff {
            written,
            added: add(measures.bytes, add(EDITION_KEY_BYTES as u64, envelope)?)?,
            ..RowDiff::default()
        }
        .combined(attestation)?;
        Ok(ControlFlow::Continue(
            PhysicalChanges::builder()
                .rows(rows)
                .productions_added(1)
                .productions_removed(0)
                .attestations(attestation)
                .build(),
        ))
    }
}
use std::ops::ControlFlow;
