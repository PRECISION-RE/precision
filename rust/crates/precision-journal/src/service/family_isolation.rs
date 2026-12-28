use precision_resource_bounds::{ResourceAdmission, ScopedMemory};
use precision_store::{Store, StoreRead, StoreWriter};
use std::ops::ControlFlow;

use super::isolation_history::IsolationHistory;
use super::prepared_family_isolation::PreparedFamilyIsolation;
use crate::derived::{
    IsolationBuffer, isolate_generations, read_catalog_if_initialized, scan_family_faults,
    scan_namespace_faults,
};
use crate::{
    DerivedError, FamilyIsolation, IsolationCause, Journal, JournalError, OpeningCheckpoint,
};

impl<S: Store> Journal<S> {
    /// Seals the families whose rows or root are structurally unreadable and fences the namespaces whose own rows are
    /// damaged, or returns the refusal that led here.
    ///
    /// Only established damage isolates. A row whose key no grammar of its family spells, or a selected family whose
    /// root does not read, blames the family: it is sealed. A namespace whose route, header key and rows name it and
    /// whose rows are damaged is blamed alone: its route is withdrawn, its rows stay where they are, and the next
    /// generation is where it is published again. A resource limit, a row that names no routed namespace, and every
    /// failure of the layout directory, the schema or the backend are returned unchanged, because none of them is
    /// damage a family or a namespace can be blamed for. Every fault of every active family is collected before
    /// anything is written, so one open makes one transition, and it is found again inside the writer that commits it,
    /// so a store that changed since the refusal is classified afresh.
    ///
    /// The sealed and fenced rows are kept byte for byte; the namespaces that lost their rows lose their baselines and
    /// return pending until a human confirms the next candidate.
    ///
    /// # Errors
    ///
    /// `cause` when there is nothing to isolate, the refusals of the transition, and the store errors. A commit whose
    /// outcome is unknown returns [`JournalError::CommitUncertain`]; the next open reads the actual selector and
    /// either finds the damage isolated or classifies it again.
    pub(super) fn isolate_damage<'workspace, A>(
        &self,
        cause: JournalError,
        invalid_root: Option<crate::FamilyGeneration>,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        opening: &OpeningCheckpoint<'_>,
    ) -> Result<ControlFlow<(), PreparedFamilyIsolation<'workspace>>, JournalError>
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        let checkpoint = &|| opening.check();
        let revalidation = match &cause {
            JournalError::Derived(DerivedError::ClaimShapeRevalidation(proof)) => {
                Some((proof.namespace(), proof.generation()))
            }
            JournalError::Derived(DerivedError::ClaimIdentityRevalidation(proof)) => {
                Some((proof.namespace(), proof.generation()))
            }
            JournalError::Derived(derived)
                if invalid_root.is_some()
                    || derived.proved_namespace_owner().is_some()
                    || !derived.prevents_damage_attribution() =>
            {
                derived.proved_namespace_owner()
            }
            _ => return Err(cause),
        };
        let mut writer = self.store.write()?;
        let std::ops::ControlFlow::Continue(faults) =
            scan_family_faults(&writer, memory, checkpoint)?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        let proved_root_fault = faults
            .iter()
            .find(|fault| fault.site == crate::FamilyFaultSite::Root)
            .map(|fault| fault.generation);
        if invalid_root.is_some() && invalid_root != proved_root_fault {
            return Err(cause);
        }
        let mut seal = IsolationBuffer::new(memory);
        seal.reserve(faults.len())?;
        for fault in faults.iter() {
            seal.push(fault.generation)?;
        }
        seal.entries.dedup();
        let std::ops::ControlFlow::Continue(fenced) =
            scan_namespace_faults(&writer, &seal.entries, memory, checkpoint)?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        if let Some((namespace, generation)) = revalidation {
            let mut proved = false;
            for fencing in fenced.iter() {
                let checked = checkpoint();
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(std::ops::ControlFlow::Break(()));
                }
                checked?;
                if &fencing.namespace == namespace && &fencing.generation == generation {
                    proved = true;
                    break;
                }
            }
            if !proved {
                return Err(cause);
            }
        }
        if faults.is_empty() && fenced.is_empty() {
            return Err(cause);
        }
        let mut fence = IsolationBuffer::new(memory);
        fence.reserve(fenced.len())?;
        for fencing in fenced.iter() {
            fence.push((fencing.namespace, fencing.generation))?;
        }
        let std::ops::ControlFlow::Continue(advance) = isolate_generations(
            &mut writer,
            &seal.entries,
            &fence.entries,
            &self.bounds,
            memory,
            checkpoint,
            proved_root_fault,
        )?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        drop(fence);
        drop(seal);
        // The new state is read back through the same writer before anything is committed: a store whose other
        // damage this transition does not handle keeps its original state and its original refusal.
        let ControlFlow::Continue(cause) =
            recheck_staged_isolation(&writer, memory, opening, cause)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let cause = IsolationCause::prepare(memory, cause)?;
        let report = FamilyIsolation::prepare(memory, cause, faults, fenced, advance)?;
        let history = IsolationHistory::prepare_next(memory, report)?;
        let ControlFlow::Continue(prepared) =
            PreparedFamilyIsolation::prepare(memory, history, self.instance, || {
                Self::commit_isolation(writer, checkpoint)
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Self::log_isolation(prepared.latest());
        Ok(ControlFlow::Continue(prepared))
    }

    fn log_isolation(report: &FamilyIsolation) {
        let fenced_namespaces = std::fmt::from_fn(|formatter| {
            formatter
                .debug_list()
                .entries(report.fenced.iter().map(|fencing| fencing.namespace))
                .finish()
        });
        tracing::warn!(
            cause = ?report.cause,
            faults = ?report.faults,
            fenced = ?fenced_namespaces,
            sealed = ?report.advance.sealed,
            opened = report.advance.opened.get(),
            withdrawn_namespaces = report.advance.withdrawn.len(),
            "damaged derived rows isolated; their namespaces lost their baselines"
        );
    }

    fn commit_isolation(
        writer: impl StoreWriter,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<()>, JournalError> {
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        writer
            .commit()
            .map_err(|source| JournalError::CommitUncertain {
                sequence: None,
                source,
            })?;
        Ok(ControlFlow::Continue(()))
    }
}

fn recheck_staged_isolation<A>(
    writer: &impl StoreRead,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &OpeningCheckpoint<'_>,
    cause: JournalError,
) -> Result<ControlFlow<(), JournalError>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let checkpoint_refused = std::cell::Cell::new(false);
    let frame = memory.reserve(size_of_val(&checkpoint_refused) as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(Into::<DerivedError>::into)?;
    let checked = checkpoint.report_to(&checkpoint_refused);
    match read_catalog_if_initialized(writer, memory, &checked) {
        Ok(ControlFlow::Continue(_)) => Ok(ControlFlow::Continue(cause)),
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Err(remaining)
            if !checkpoint_refused.get()
                && matches!(&remaining, JournalError::Derived(damage)
                if damage.proved_namespace_owner().is_some()
                    || !damage.prevents_damage_attribution()) =>
        {
            tracing::warn!(
                ?remaining,
                "damage beyond the isolation remains; the open is refused and nothing was sealed or fenced"
            );
            Err(cause)
        }
        Err(remaining) => Err(remaining),
    }
}

#[cfg(test)]
mod tests {
    use precision_fixtures::all_table_rows;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    use super::*;
    use crate::FamilyGeneration;
    use crate::constants::STATE_TABLE;
    use crate::derived::{DERIVED_INITIALIZED_KEY, DERIVED_INITIALIZED_VALUE, FamilyTables};

    #[test]
    fn staged_isolation_releases_the_writer_on_the_original_recheck_refusal() {
        let (_directory, store, _, header) = crate::derived::test_pending_header_catalogue(0);
        let namespace = header.recipe.namespace().unwrap();
        let generation = FamilyGeneration::FIRST;
        let mut writer = store.write().unwrap();
        let tables = FamilyTables::of(generation);
        let identity = namespace.identity();
        let namespace_key = identity.digest();
        let source = writer
            .scan_from(tables.namespaces().unwrap(), namespace_key, 2)
            .unwrap()
            .into_iter()
            .find(|row| {
                row.key().starts_with(namespace_key) && row.key().len() == 2 * namespace_key.len()
            })
            .expect("one immutable production");
        let mut item = source.key().to_vec();
        item.push(1);
        item.extend_from_slice(&[0xab; 32]);
        writer.put(tables.items().unwrap(), &item, b"{}").unwrap();
        writer
            .put(
                STATE_TABLE,
                DERIVED_INITIALIZED_KEY,
                DERIVED_INITIALIZED_VALUE,
            )
            .unwrap();
        writer.commit().unwrap();
        let before = all_table_rows(&store);
        let mut writer = store.write().unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let cause = read_catalog_if_initialized(&writer, &memory, &OpeningCheckpoint::infallible())
            .unwrap_err();
        assert!(
            matches!(&cause, JournalError::Derived(DerivedError::ContentDigestMismatch { namespace: damaged, .. }) if *damaged == namespace)
        );
        let advance = isolate_generations(
            &mut writer,
            &[],
            &[(namespace, generation)],
            &bounds,
            &memory,
            &|| Ok(()),
            None,
        )
        .unwrap()
        .continue_value()
        .expect("staging completes");
        let refusal = recheck_staged_isolation(
            &writer,
            &memory,
            &OpeningCheckpoint::journal(&|| {
                Err(JournalError::ResourceAdmission(
                    ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassTimeBudget,
                        limit: 17,
                        attempted: 18,
                    },
                ))
            }),
            cause,
        )
        .unwrap_err();
        assert!(matches!(
            refusal,
            JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 17,
                attempted: 18,
            })
        ));
        drop(advance);
        drop(writer);
        assert_eq!(all_table_rows(&store), before);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
