use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_resource_bounds::ResourceAdmission;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};
use precision_store::{StoreRead, StoreWriter};

use super::constants::PRECEDING_ROLE_COUNT;
use super::control_record::PreparedControl;
use super::{NamespaceChange, TransitionError};
use crate::derived::FamilyTables;
use crate::derived::accounting::RowDiff;
use crate::derived::storage::editions::PhysicalChanges;
use crate::derived::storage::editions::control::{NamespaceControl, ReservedControlReferences};
use crate::derived::storage::editions::identity::EditionIdentity;
use crate::derived::storage::editions::location::EditionLocation;
use crate::derived::storage::editions::release::PreparedRelease;
use crate::derived::storage::editions::resolve::{
    ResolvedProductionFacts, read_production_facts, read_production_with_control,
};
use crate::derived::storage::editions::staging::namespace::PreparedNamespace;
use crate::derived::storage::namespace_measures::NamespaceMeasures;
use crate::{DerivedError, JournalError, NamespaceSource, NamespaceState, PendingCause};

/// Complete proposed roles and finite preceding-source releases, prepared without effects.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(in crate::derived::storage) struct PreparedNamespaceChange<
    'candidate,
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    tables: &'memory FamilyTables,
    production: Option<PreparedNamespace<'candidate, 'memory, 'resources, A>>,
    control: PreparedControl<'candidate, 'memory, 'resources, A>,
    releases: PrecedingReleases<'memory, 'resources, A>,
    changes: PhysicalChanges,
    _reservation: MemoryReservation<'memory, 'resources, A>,
}

impl<'candidate, 'memory, 'resources, A> PreparedNamespaceChange<'candidate, 'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    /// Resolves both old roles and the requested baseline before preparing source effects.
    ///
    /// # Errors
    /// Missing or unverified source, inconsistent baseline, original admission or checkpoint refusal.
    pub(in crate::derived::storage::editions) fn prepare(
        writer: &impl StoreWriter,
        change: &NamespaceChange<'candidate, 'memory>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, TransitionError> {
        let &NamespaceChange {
            namespace,
            tables,
            candidate,
            attestation,
            state,
            confirmed_digest,
        } = change;
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let with_production = candidate.is_some();
        let own_bytes = Self::preparation_bytes(with_production);
        let reservation = memory
            .reserve(own_bytes as u64)
            .map_err(Into::<DerivedError>::into)
            .map_err(JournalError::from)?;
        if candidate.is_none() && attestation.is_some() {
            return Err(TransitionError::AttestationWithoutCandidate { namespace });
        }
        let ControlFlow::Continue(mut preceding) = PrecedingSources::read(
            writer,
            tables,
            &namespace,
            with_production,
            memory,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let production = if let Some(candidate) = candidate {
            let ControlFlow::Continue(production) =
                PreparedNamespace::prepare(namespace, candidate, attestation, memory, checkpoint)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            Some(production)
        } else {
            None
        };
        let (observed_edition, observed_measures) = if let Some(production) = &production {
            (production.location().edition, production.measures())
        } else {
            let observed = preceding
                .observed
                .as_ref()
                .ok_or(TransitionError::MissingObserved { namespace })?;
            (observed.location.edition, observed.measures.measures())
        };
        let next = preceding.propose_control(
            &namespace,
            observed_edition,
            observed_measures,
            confirmed_digest,
            state,
        )?;
        let previous = preceding.take_control(with_production);
        let ControlFlow::Continue(control) =
            PreparedControl::prepare(writer, tables, namespace, next, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let mut changes = Self::control_changes(control.writes());
        if let Some(production) = &production {
            let ControlFlow::Continue(added) =
                production_changes(writer, tables, production, previous.as_ref(), checkpoint)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if let Some(added) = added {
                changes = changes.combined(added).map_err(JournalError::from)?;
            }
        }
        let ControlFlow::Continue(releases) =
            prepare_releases(writer, tables, &control, previous, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        for release in releases.iter().flatten() {
            changes = changes
                .combined(release.physical_changes())
                .map_err(JournalError::from)?;
        }
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(
            Self::builder()
                .tables(tables)
                .maybe_production(production)
                .control(control)
                .releases(releases)
                .changes(changes)
                .reservation(reservation)
                .build(),
        ))
    }

    fn control_changes(rows: RowDiff) -> PhysicalChanges {
        PhysicalChanges::builder()
            .rows(rows)
            .productions_added(0)
            .productions_removed(0)
            .attestations(RowDiff::default())
            .build()
    }

    fn preparation_bytes(with_production: bool) -> usize {
        if with_production {
            // Before staging an immutable source, preserve the original
            // admission for its complete result and enclosing operation.
            size_of::<Self>()
        } else {
            // A lifecycle change has no candidate payload. Its control and
            // any actual release retain their own individually admitted facts.
            size_of::<Self>()
                - size_of::<PreparedNamespace<'_, '_, '_, A>>()
                - size_of::<PreparedControl<'_, '_, '_, A>>()
                - PRECEDING_ROLE_COUNT * size_of::<PreparedRelease<'_, '_, A>>()
        }
    }

    /// Complete proposed source/control/release figures, available before staging begins.
    pub(in crate::derived::storage) fn physical_changes(&self) -> PhysicalChanges {
        self.changes
    }

    /// Prepares one actual catalogue writer change with its original chained refusal.
    #[tracing::instrument(level = "info", skip_all, err)]
    pub(in crate::derived::storage) fn prepare_catalog(
        writer: &impl StoreWriter,
        change: &NamespaceChange<'candidate, 'memory>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        Self::prepare(writer, change, memory, checkpoint).map_err(TransitionError::into_journal)
    }

    /// Stages one prepared catalogue change inside its still-owned enclosing transaction.
    pub(in crate::derived::storage) fn stage_catalog(
        &mut self,
        writer: &mut impl StoreWriter,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), RowDiff>, JournalError> {
        self.stage_rows(writer, checkpoint)
            .map_err(TransitionError::into_journal)
    }

    /// Applies this prepared change while the enclosing owner retains it and owns the writer.
    pub(in crate::derived::storage::editions) fn stage_rows(
        &mut self,
        writer: &mut impl StoreWriter,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), RowDiff>, TransitionError> {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)
            .map_err(JournalError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let mut applied = match &self.production {
            Some(production) => {
                let ControlFlow::Continue(production_rows) =
                    production.stage_rows(writer, self.tables, checkpoint)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                production_rows
            }
            None => RowDiff::default(),
        };
        let ControlFlow::Continue(control) = self.control.stage(writer, self.tables, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        applied = applied.combined(control).map_err(JournalError::from)?;
        for release in &mut self.releases {
            if let Some(release) = release.take() {
                let ControlFlow::Continue(released) = release.release(writer, checkpoint)? else {
                    return Ok(ControlFlow::Break(()));
                };
                applied = applied.combined(released).map_err(JournalError::from)?;
            }
        }
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if applied != self.changes.rows {
            return Err(TransitionError::RowChanges {
                expected: self.changes.rows,
                actual: applied,
            });
        }
        Ok(ControlFlow::Continue(applied))
    }
}

type PrecedingReleases<'memory, 'resources, A> =
    [Option<PreparedRelease<'memory, 'resources, A>>; PRECEDING_ROLE_COUNT];

/// Stored control of a namespace with the verified productions its roles name.
struct PrecedingSources<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    control: Option<ReservedControlReferences<'memory, 'resources, A>>,
    observed: Option<ResolvedProductionFacts<'memory, 'resources, A>>,
    confirmed: Option<ResolvedProductionFacts<'memory, 'resources, A>>,
    shared_confirmation: bool,
}

impl<'memory, 'resources, A> PrecedingSources<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    fn read(
        reader: &impl StoreRead,
        tables: &FamilyTables,
        namespace: &NamespaceId,
        with_production: bool,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), Self>, TransitionError> {
        let ControlFlow::Continue(control) =
            NamespaceControl::find_stored(reader, tables, namespace, memory)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let Some(control) = control else {
            return Ok(ControlFlow::Continue(Self {
                control: None,
                observed: None,
                confirmed: None,
                shared_confirmation: false,
            }));
        };
        let reuse_control = !with_production && reader.has_stable_read_view();
        let (control, observed) = if reuse_control {
            let observed = read_production_with_control(
                reader,
                tables,
                (namespace, NamespaceSource::Observed),
                memory,
                control,
            )?;
            (None, observed)
        } else {
            let observed = read_production_facts(
                reader,
                tables,
                *namespace,
                NamespaceSource::Observed,
                memory,
            )?;
            (Some(control), observed)
        };
        let ControlFlow::Continue(observed) = observed else {
            return Ok(ControlFlow::Break(()));
        };
        let shared_confirmation = reuse_control
            && observed
                .as_ref()
                .is_some_and(ResolvedProductionFacts::shares_accepted_confirmation);
        let confirmed = if shared_confirmation {
            None
        } else {
            let ControlFlow::Continue(confirmed) = read_production_facts(
                reader,
                tables,
                *namespace,
                NamespaceSource::Confirmed,
                memory,
            )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            confirmed
        };
        for source in [observed.as_ref(), confirmed.as_ref()]
            .into_iter()
            .flatten()
        {
            if require_verified(reader, source, checkpoint)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(Self {
            control,
            observed,
            confirmed,
            shared_confirmation,
        }))
    }

    fn propose_control<'state>(
        &self,
        namespace: &NamespaceId,
        observed: EditionIdentity,
        measures: &NamespaceMeasures,
        confirmed_digest: Option<InputIdentity>,
        state: &'state NamespaceState,
    ) -> Result<NamespaceControl<&'state NamespaceState>, TransitionError> {
        let confirmed = match confirmed_digest {
            None => None,
            Some(digest) if digest == measures.content_digest => {
                if !measures.read_revision_present {
                    return Err(TransitionError::UnacceptedBaseline {
                        namespace: *namespace,
                    });
                }
                Some(observed)
            }
            Some(digest) => {
                let confirmed = if self.shared_confirmation {
                    &self.observed
                } else {
                    &self.confirmed
                };
                let source = confirmed
                    .as_ref()
                    .filter(|source| source.measures.content_digest() == digest)
                    .ok_or(TransitionError::MissingConfirmed {
                        namespace: *namespace,
                        digest,
                    })?;
                if !source.measures.measures().read_revision_present {
                    return Err(TransitionError::UnacceptedBaseline {
                        namespace: *namespace,
                    });
                }
                Some(source.location.edition)
            }
        };
        if matches!(state, NamespaceState::Current) && confirmed != Some(observed) {
            return Err(TransitionError::CurrentWithoutObservedBaseline {
                namespace: *namespace,
            });
        }
        if matches!(
            state,
            NamespaceState::Pending {
                cause: PendingCause::BaselineUnavailable { .. }
            }
        ) && confirmed.is_some()
        {
            return Err(TransitionError::UnavailableWithConfirmed {
                namespace: *namespace,
            });
        }
        Ok(NamespaceControl {
            observed,
            confirmed,
            state,
        })
    }

    fn take_control(
        &mut self,
        with_production: bool,
    ) -> Option<ReservedControlReferences<'memory, 'resources, A>> {
        let control = self.control.take().or_else(|| {
            self.observed
                .take()
                .map(ResolvedProductionFacts::into_control)
        });
        if !with_production {
            drop(self.observed.take());
            drop(self.confirmed.take());
        }
        control
    }
}

/// Figures of a production no preceding role owns, absent when one already does.
fn production_changes<A>(
    reader: &impl StoreRead,
    tables: &FamilyTables,
    production: &PreparedNamespace<'_, '_, '_, A>,
    previous: Option<&ReservedControlReferences<'_, '_, A>>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Option<PhysicalChanges>>, TransitionError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let location = production.location();
    if previous.is_some_and(|previous| previous.references().owns(location.edition)) {
        return Ok(ControlFlow::Continue(None));
    }
    let mut exists = false;
    reader
        .visit(
            tables.namespaces().map_err(JournalError::from)?,
            &location.key(),
            &mut |_, _| {
                exists = true;
                ControlFlow::Continue(())
            },
        )
        .map_err(JournalError::from)?;
    if exists {
        return Err(TransitionError::UnownedCandidate {
            location: *location,
        });
    }
    Ok(production.physical_changes(checkpoint)?.map_continue(Some))
}

/// Releases of the preceding editions the proposed control no longer names, in role order.
fn prepare_releases<'memory, 'resources, A>(
    reader: &impl StoreRead,
    tables: &'memory FamilyTables,
    control: &PreparedControl<'_, 'memory, 'resources, A>,
    previous: Option<ReservedControlReferences<'memory, 'resources, A>>,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), PrecedingReleases<'memory, 'resources, A>>, TransitionError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut releases = [None, None];
    let Some(previous) = previous else {
        return Ok(ControlFlow::Continue(releases));
    };
    let references = previous.references();
    let preceding_observed = references.observed();
    let preceding_confirmed = references
        .confirmed()
        .filter(|edition| *edition != preceding_observed);
    for (destination, edition) in releases
        .iter_mut()
        .zip([Some(preceding_observed), preceding_confirmed])
    {
        let Some(edition) = edition else {
            continue;
        };
        if edition == control.value.observed || control.value.confirmed == Some(edition) {
            continue;
        }
        let ControlFlow::Continue(release) = PreparedRelease::prepare(
            reader,
            tables,
            EditionLocation {
                namespace: control.namespace,
                edition,
            },
            Some(&control.value),
            memory,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        *destination = Some(release);
    }
    Ok(ControlFlow::Continue(releases))
}

fn require_verified<A>(
    reader: &impl StoreRead,
    source: &ResolvedProductionFacts<'_, '_, A>,
    checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
) -> Result<ControlFlow<()>, TransitionError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let ControlFlow::Continue(verified) = source.verify_items(reader, checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    if let Some(outcome) = verified.unverified {
        return Err(TransitionError::Unverified { outcome });
    }
    Ok(ControlFlow::Continue(()))
}
