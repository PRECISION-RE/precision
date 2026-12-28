use std::ops::{Bound, ControlFlow};

use precision_claims::{NamespaceId, ReadCertificate};
use precision_project_format::{CompareSink, EmissionError, EmissionMode};
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::ScopedMemory;
use precision_store::{StoreRead, TableName};

use super::super::emission::{CanonicalEmissionError, EMISSION_FRAME_BYTES, emit};
use super::super::ordinal::require_ordinal_suffix;
use super::super::stored_row::validate_read_observation_in;
use crate::derived::accounting::add;
use crate::{DerivedError, JournalError};

/// Declared source completeness and the candidate certificate borrowed for comparison.
#[derive(bon::Builder)]
pub(in crate::derived) struct ReadComparison<'certificate> {
    namespace: NamespaceId,
    expected: u64,
    reads: &'certificate ReadCertificate,
}

impl ReadComparison<'_> {
    /// Validates every original ordinal and canonical row before returning equality.
    ///
    /// Inequality never skips later source validation or turns incomplete storage into an empty certificate.
    ///
    /// # Errors
    /// Original source, ordinal, count, memory, checkpoint or backend refusal.
    pub(in crate::derived) fn compare_in<A>(
        &self,
        reader: &(impl StoreRead + ?Sized),
        table: TableName<'_>,
        prefix: &[u8],
        memory: &ScopedMemory<'_, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), bool>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = memory
            .reserve(Self::comparison_workspace())
            .map_err(Into::<DerivedError>::into)?;
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let expected = self.reads.observations();
        let mut equal = u64::try_from(expected.len()).ok() == Some(self.expected);
        let mut seen = 0_u64;
        let mut failure = None;
        let mut stopped = false;
        let visited = reader.visit_range(
            table,
            Bound::Included(prefix),
            Bound::Unbounded,
            &mut |key, bytes| {
                let Some(suffix) = key.strip_prefix(prefix) else {
                    return ControlFlow::Break(());
                };
                let checked = (|| {
                    if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    require_ordinal_suffix(self.namespace, suffix, seen)?;
                    if validate_read_observation_in(bytes, memory)?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    if let Some(observation) = usize::try_from(seen)
                        .ok()
                        .and_then(|position| expected.get(position))
                    {
                        let mut sink = CompareSink::new(bytes);
                        match emit(observation, EmissionMode::Record, &mut sink, checkpoint)
                            .and_then(|flow| match flow {
                                ControlFlow::Continue(()) => sink
                                    .finish()
                                    .map(ControlFlow::Continue)
                                    .map_err(CanonicalEmissionError::Emission),
                                ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
                            }) {
                            Ok(ControlFlow::Continue(())) => {}
                            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                            Err(CanonicalEmissionError::Emission(EmissionError::Mismatch)) => {
                                equal = false;
                            }
                            Err(cause) => return Err(cause.into_journal()),
                        }
                    } else {
                        equal = false;
                    }
                    seen = add(seen, 1)?;
                    Ok(ControlFlow::Continue(()))
                })();
                match checked {
                    Ok(ControlFlow::Continue(())) => ControlFlow::Continue(()),
                    Ok(ControlFlow::Break(())) => {
                        stopped = true;
                        ControlFlow::Break(())
                    }
                    Err(cause) => {
                        match crate::derived::projection_entry() {
                            Ok(ControlFlow::Continue(())) => failure = Some(cause),
                            Ok(ControlFlow::Break(())) => stopped = true,
                            Err(protocol) => failure = Some(protocol),
                        }
                        ControlFlow::Break(())
                    }
                }
            },
        );
        if let Some(cause) = failure {
            return Err(cause);
        }
        if stopped {
            return Ok(ControlFlow::Break(()));
        }
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        visited?;
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if seen != self.expected {
            return Err(DerivedError::IncompleteNamespace {
                namespace: self.namespace,
            }
            .into());
        }
        Ok(ControlFlow::Continue(equal))
    }

    const fn comparison_workspace() -> u64 {
        (size_of::<Self>()
            + size_of::<u64>()
            + size_of::<bool>()
            + size_of::<Option<JournalError>>()
            + size_of::<CompareSink<'_>>()
            + size_of::<Result<ControlFlow<()>, CanonicalEmissionError>>()
            + EMISSION_FRAME_BYTES) as u64
    }
}

#[cfg(test)]
mod tests;
