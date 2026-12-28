//! Generation advance: opens a fresh family, moves the layout selector to it, and seals the families being
//! superseded, withdrawing every route that reaches a sealed family.
//!
//! Sealing a family never rewrites it: its tables and rows stay exactly as they were, named by no route and read by
//! no reader. The advance runs inside the caller's transaction and commits nothing, so the descriptors, the routes,
//! the selector and the successor catalogue root become visible together.

use std::num::NonZeroU64;
use std::ops::{Bound, ControlFlow};

use precision_claims::NamespaceId;
use precision_store::{StoreRead, StoreWriter};

use super::routes::{route_bytes, route_key};
use super::{
    FamilyDirectory, ScopedFamilyDirectory, record_baseline_loss, remove_route,
    selected_generation, write_fence,
};
use crate::constants::STATE_TABLE;
use crate::derived::accounting::add;
use crate::derived::storage::cursor::namespace_of_key;
use crate::derived::storage::{CatalogRoot, ReservedCatalogRoot};
use crate::derived::{
    DERIVED_CATALOG_KEY, DerivedError, FamilyTables, INCARNATION_BYTES, ScopedFamilyTables, Totals,
    family_row_bytes, recounted_totals,
};
use crate::schema::{
    BaselineLossCause, FamilyDescriptor, FamilyGeneration, FamilyState, LAYOUT_SELECTOR_KEY,
    LayoutSelector, NamespaceRoute,
};
use crate::{JournalError, Sequence};
use precision_binary_model::InputIdentity;
use precision_project_format::encode_record;
use precision_resource_bounds::{
    DetachedMemoryReservation, ResourceAdmission, ResourceBounds, ScopedMemory,
};

use crate::derived::IsolationBuffer;

/// What one generation advance did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationAdvance {
    /// The generations sealed, in generation order.
    pub sealed: Vec<FamilyGeneration>,
    /// The generation opened and now selected.
    pub opened: FamilyGeneration,
    /// The namespaces whose routes were withdrawn, in namespace key order.
    pub withdrawn: Vec<NamespaceId>,
}

pub(crate) struct PreparedGenerationAdvance {
    pub(crate) advance: GenerationAdvance,
    pub(crate) sealed: Option<DetachedMemoryReservation>,
    pub(crate) withdrawn: Option<DetachedMemoryReservation>,
}

struct GenerationTransition<'workspace, 'resources, A: ResourceAdmission + ?Sized> {
    sealed: IsolationBuffer<'workspace, 'resources, A, FamilyGeneration>,
    opened: FamilyGeneration,
    withdrawn: IsolationBuffer<'workspace, 'resources, A, NamespaceId>,
}

/// How the successor root derives its totals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Accounting {
    /// The stored root is trusted: the totals move by what the advance removed and recorded.
    Adjust,
    /// The stored root is suspect or unreadable: the totals are counted from the rows that remain.
    Recount,
}

/// Families to seal and namespaces to fence, with the way the successor root is derived.
#[derive(Clone, Copy)]
struct TransitionRequest<'request> {
    seal: &'request [FamilyGeneration],
    fence: &'request [(NamespaceId, FamilyGeneration)],
    bounds: &'request ResourceBounds,
    accounting: Accounting,
    invalid_root: Option<FamilyGeneration>,
}

/// Opens the next family generation, selects it, and seals the families named by `seal`.
///
/// The routes that reach a sealed family are withdrawn and leave the catalogue accounting, while the rows of a sealed
/// family stay counted in the total: their bytes are fixed in its descriptor. The successor catalogue root is
/// written in the new family, and the store the transition leaves is admitted against the bounds by the one optional
/// growth predicate once the rows are staged, a refusal dropping the transaction with nothing of it written. It keeps the incarnation
/// unless the selected family is sealed, in which case a fresh incarnation is issued so that nothing written under
/// the old incarnation is accepted. The revision advances once.
///
/// # Errors
///
/// [`DerivedError::UnknownFamily`] and [`DerivedError::FamilyAlreadySealed`] for a generation that cannot be sealed,
/// [`DerivedError::GenerationsExhausted`] when no generation number follows the newest,
/// [`DerivedError::MissingCatalog`] before the catalogue is initialized, the resource refusal of a total the bounds
/// do not admit, the checked accounting and revision refusals, and the store errors.
pub(crate) fn advance_generation(
    writer: &mut impl StoreWriter,
    seal: &[FamilyGeneration],
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), GenerationAdvance>, JournalError> {
    let memory = ScopedMemory::new(bounds);
    let request = TransitionRequest {
        seal,
        fence: &[],
        bounds,
        accounting: Accounting::Adjust,
        invalid_root: None,
    };
    Ok(
        transition(writer, request, &memory, &|| Ok(()))?.map_continue(|transition| {
            GenerationAdvance {
                sealed: transition.sealed.entries,
                opened: transition.opened,
                withdrawn: transition.withdrawn.entries,
            }
        }),
    )
}

/// Seals the families `seal` names because their rows or their root no key grammar of the family spells, and fences
/// the namespaces `fence` names because their own rows in a family that stays active are damaged.
///
/// The transition is the advance, except that the damaged root is never trusted: the successor root is counted from
/// the rows of the families that remain, the sealed bytes, the fence records and the baseline loss records, and a
/// catalogue whose root does not read takes a fresh incarnation and a fresh revision counter. A fenced namespace
/// keeps its rows where they are; the generation opened here is where its next publication is allocated, so the
/// fenced rows are never overwritten.
///
/// # Errors
///
/// The refusals of [`advance_generation`], except [`DerivedError::MissingCatalog`].
pub(crate) fn isolate_generations<A>(
    writer: &mut impl StoreWriter,
    seal: &[FamilyGeneration],
    fence: &[(NamespaceId, FamilyGeneration)],
    bounds: &ResourceBounds,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    invalid_root: Option<FamilyGeneration>,
) -> Result<ControlFlow<(), PreparedGenerationAdvance>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let request = TransitionRequest {
        seal,
        fence,
        bounds,
        accounting: Accounting::Recount,
        invalid_root,
    };
    let ControlFlow::Continue(transition) = transition(writer, request, memory, checkpoint)? else {
        return Ok(ControlFlow::Break(()));
    };
    let sealed = transition.sealed.into_owned()?;
    let withdrawn = transition.withdrawn.into_owned()?;
    Ok(ControlFlow::Continue(PreparedGenerationAdvance {
        advance: GenerationAdvance {
            sealed: sealed.entries,
            opened: transition.opened,
            withdrawn: withdrawn.entries,
        },
        sealed: sealed.custody,
        withdrawn: withdrawn.custody,
    }))
}

fn transition<'workspace, 'resources, A>(
    writer: &mut impl StoreWriter,
    request: TransitionRequest<'_>,
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), GenerationTransition<'workspace, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let TransitionRequest {
        seal,
        fence,
        bounds,
        accounting,
        invalid_root,
    } = request;
    let ControlFlow::Continue(before) =
        crate::derived::physical_measures(writer, memory, checkpoint, invalid_root, fence)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let mut census_checkpoint = || crate::derived::checked_checkpoint(&mut || checkpoint());
    let ControlFlow::Continue(directory) =
        ScopedFamilyDirectory::read(writer, memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let view = directory.view();
    let selected = selected_generation(writer)?;
    let sealing = generations_to_seal(&view, seal, memory)?;
    let stored = match accounting {
        Accounting::Adjust => {
            ReservedCatalogRoot::read_stored_checked(writer, memory, checkpoint)?.map_continue(Some)
        }
        Accounting::Recount if invalid_root == Some(selected) => ControlFlow::Continue(None),
        Accounting::Recount => readable_root(writer, memory, checkpoint)?,
    };
    let ControlFlow::Continue(stored) = stored else {
        return Ok(ControlFlow::Break(()));
    };
    let opened = view
        .newest()
        .and_then(|newest| newest.get().checked_add(1))
        .and_then(NonZeroU64::new)
        .map(FamilyGeneration::new)
        .ok_or(DerivedError::GenerationsExhausted)?;
    let ControlFlow::Continue((mut withdrawn, removed)) =
        withdraw_routes(writer, &sealing.entries, memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    // A sealed family stays protected retention: its bytes keep counting in the total, fixed in its descriptor.
    let mut retained = IsolationBuffer::new(memory);
    retained.reserve(sealing.entries.len())?;
    for generation in &sealing.entries {
        let ControlFlow::Continue(bytes) =
            family_row_bytes(writer, *generation, memory, &mut census_checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        retained.push((*generation, bytes))?;
    }
    let ControlFlow::Continue(recorded) = record_withdrawals(
        writer,
        fence,
        &mut withdrawn,
        memory,
        &mut census_checkpoint,
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let stored_root = stored.as_ref().map(ReservedCatalogRoot::root);
    let totals = if let (Some(root), Accounting::Adjust) = (stored_root, accounting) {
        adjusted_totals(root, removed, recorded, &withdrawn.entries)?
    } else {
        let ControlFlow::Continue(totals) = recounted_totals(
            writer,
            &view,
            &retained.entries,
            memory,
            &mut census_checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        totals
    };
    let successor = successor_root(stored_root, &sealing.entries, selected, &totals)?;
    drop(stored);
    drop(directory);
    write_transition(writer, &retained.entries, opened, &successor)?;
    drop(retained);
    // Both branches are optional growth: the store the transition leaves is judged by the one admission against the
    // store it found, and a refusal drops the transaction with nothing of it written.
    let ControlFlow::Continue(after) =
        crate::derived::physical_measures(writer, memory, checkpoint, None, &[])?
    else {
        return Ok(ControlFlow::Break(()));
    };
    crate::derived::admit_growth(bounds, &before, &after)?;
    let withdrawn_namespaces = sorted_withdrawals(withdrawn, memory)?;
    Ok(ControlFlow::Continue(GenerationTransition {
        sealed: sealing,
        opened,
        withdrawn: withdrawn_namespaces,
    }))
}

fn successor_root(
    stored_root: Option<&CatalogRoot>,
    sealing: &[FamilyGeneration],
    selected: FamilyGeneration,
    totals: &Totals,
) -> Result<CatalogRoot, DerivedError> {
    Ok(CatalogRoot {
        incarnation: match stored_root {
            Some(root) if !sealing.contains(&selected) => root.incarnation,
            _ => fresh_incarnation()?,
        },
        revision: stored_root
            .map_or(Sequence::NONE, |root| root.revision)
            .next()
            .ok_or(DerivedError::RevisionExhausted)?,
        namespace_count: totals.namespace_count,
        cumulative_bytes: totals.cumulative_bytes,
    })
}

fn generations_to_seal<'memory, 'resources, A>(
    view: &FamilyDirectory<impl AsRef<[FamilyDescriptor]>>,
    seal: &[FamilyGeneration],
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<IsolationBuffer<'memory, 'resources, A, FamilyGeneration>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut sealing = IsolationBuffer::new(memory);
    sealing.reserve(seal.len())?;
    sealing.entries.extend_from_slice(seal);
    sealing.entries.sort_unstable();
    sealing.entries.dedup();
    require_sealable(view, &sealing.entries)?;
    Ok(sealing)
}

fn sorted_withdrawals<'memory, 'resources, A>(
    withdrawn: IsolationBuffer<'_, '_, A, (NamespaceId, FamilyGeneration)>,
    memory: &'memory ScopedMemory<'resources, A>,
) -> Result<IsolationBuffer<'memory, 'resources, A, NamespaceId>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut withdrawn_namespaces = IsolationBuffer::new(memory);
    withdrawn_namespaces.reserve(withdrawn.entries.len())?;
    withdrawn_namespaces
        .entries
        .extend(withdrawn.entries.iter().map(|(namespace, _)| *namespace));
    drop(withdrawn);
    withdrawn_namespaces.entries.sort_unstable();
    Ok(withdrawn_namespaces)
}

/// Records the lost baseline of every withdrawn namespace, then fences and withdraws the namespaces of `fence`.
///
/// A withdrawn namespace keeps its history in the sealed family but loses its trusted baseline.
/// Returns the bytes of the losses the sealed families cause.
fn record_withdrawals<A>(
    writer: &mut impl StoreWriter,
    fence: &[(NamespaceId, FamilyGeneration)],
    withdrawn: &mut IsolationBuffer<'_, '_, A, (NamespaceId, FamilyGeneration)>,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut recorded: u64 = 0;
    for (namespace, sealed) in &withdrawn.entries {
        recorded = add(
            recorded,
            record_baseline_loss(writer, *namespace, BaselineLossCause::FamilySealed(*sealed))?,
        )?;
    }
    for (namespace, generation) in fence {
        let ControlFlow::Continue(names) =
            ScopedFamilyTables::read_until(*generation, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if write_fence(writer, names.tables(), *namespace, checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        remove_route(writer, *namespace)?;
        record_baseline_loss(
            writer,
            *namespace,
            BaselineLossCause::NamespaceFenced(*generation),
        )?;
        withdrawn.push((*namespace, *generation))?;
    }
    Ok(ControlFlow::Continue(recorded))
}

/// Writes the sealed descriptors, the opened descriptor, the selector and the successor root.
fn write_transition(
    writer: &mut impl StoreWriter,
    retained: &[(FamilyGeneration, u64)],
    opened: FamilyGeneration,
    successor: &CatalogRoot,
) -> Result<(), JournalError> {
    for (generation, bytes) in retained {
        writer.put(
            STATE_TABLE,
            &FamilyDescriptor::key(*generation),
            &FamilyDescriptor::active(*generation)
                .sealed(*bytes)
                .encode(),
        )?;
    }
    writer.put(
        STATE_TABLE,
        &FamilyDescriptor::key(opened),
        &FamilyDescriptor::active(opened).encode(),
    )?;
    writer.put(
        STATE_TABLE,
        LAYOUT_SELECTOR_KEY,
        &LayoutSelector::of(opened).encode(),
    )?;
    writer.put(
        FamilyTables::of(opened).catalog()?,
        DERIVED_CATALOG_KEY,
        &encode_record(successor).map_err(DerivedError::from)?,
    )?;
    Ok(())
}

/// The stored root, `None` when it is absent or does not decode: a suspect root supplies no trusted total.
/// Resource and store failures remain errors.
fn readable_root<'workspace, 'resources, A>(
    reader: &impl StoreRead,
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), Option<ReservedCatalogRoot<'workspace, 'resources, A>>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    match ReservedCatalogRoot::read_stored_checked(reader, memory, checkpoint) {
        Ok(root) => Ok(root.map_continue(Some)),
        Err(JournalError::Derived(DerivedError::MissingCatalog)) => Ok(ControlFlow::Continue(None)),
        Err(JournalError::Derived(refusal)) if !refusal.prevents_damage_attribution() => {
            Ok(ControlFlow::Continue(None))
        }
        Err(other) => Err(other),
    }
}

/// The totals of a trusted root after the routes left and the loss records entered.
fn adjusted_totals(
    root: &CatalogRoot,
    removed: u64,
    recorded: u64,
    withdrawn: &[(NamespaceId, FamilyGeneration)],
) -> Result<Totals, DerivedError> {
    let withdrawn_count = u64::try_from(withdrawn.len()).unwrap_or(u64::MAX);
    Ok(Totals {
        namespace_count: root.namespace_count.checked_sub(withdrawn_count).ok_or(
            DerivedError::AccountingOverflow {
                current: root.namespace_count,
                additional: withdrawn_count,
            },
        )?,
        cumulative_bytes: add(
            root.cumulative_bytes
                .checked_sub(removed)
                .ok_or(DerivedError::AccountingOverflow {
                    current: root.cumulative_bytes,
                    additional: removed,
                })?,
            recorded,
        )?,
    })
}

/// Refuses a generation that is not an active family of the directory.
fn require_sealable(
    directory: &FamilyDirectory<impl AsRef<[FamilyDescriptor]>>,
    sealing: &[FamilyGeneration],
) -> Result<(), DerivedError> {
    for generation in sealing {
        match directory.state_of(*generation) {
            None => {
                return Err(DerivedError::UnknownFamily {
                    generation: generation.get(),
                });
            }
            Some(FamilyState::Sealed) => {
                return Err(DerivedError::FamilyAlreadySealed {
                    generation: generation.get(),
                });
            }
            Some(FamilyState::Active) => {}
        }
    }
    Ok(())
}

/// Withdrawn namespaces, each with the generation its route named, and the bytes their routes held.
type WithdrawnRoutes<'workspace, 'resources, A> = (
    IsolationBuffer<'workspace, 'resources, A, (NamespaceId, FamilyGeneration)>,
    u64,
);

/// Deletes every route that reaches one of `sealing`, returning the namespaces they named with the generation each
/// route named, and the bytes the routes held.
fn withdraw_routes<'workspace, 'resources, A>(
    writer: &mut impl StoreWriter,
    sealing: &[FamilyGeneration],
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), WithdrawnRoutes<'workspace, 'resources, A>>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let mut matched = IsolationBuffer::new(memory);
    let mut stopped = None;
    let visited = writer.visit_range(
        STATE_TABLE,
        Bound::Included(NamespaceRoute::PREFIX),
        Bound::Unbounded,
        &mut |key, value| {
            let Some(namespace_key) = NamespaceRoute::namespace_key_of(key) else {
                return ControlFlow::Break(());
            };
            match checkpoint() {
                Ok(ControlFlow::Continue(())) => {}
                outcome => {
                    stopped = Some(outcome);
                    return ControlFlow::Break(());
                }
            }
            let decoded = NamespaceRoute::decode(value)
                .map_err(|source| JournalError::NamespaceRouteRefused { source });
            let recorded = decoded.and_then(|route| {
                let generation = route.generation();
                if sealing.contains(&generation) {
                    matched.push((namespace_of_key(namespace_key).ok(), generation))?;
                }
                Ok(())
            });
            if let Err(source) = recorded {
                stopped = Some(Err(source));
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(())
        },
    );
    if let Some(outcome) = stopped
        && outcome?.is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    visited?;
    let mut withdrawn = IsolationBuffer::new(memory);
    let mut removed: u64 = 0;
    for (namespace, generation) in &matched.entries {
        if checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let namespace = namespace.ok_or(DerivedError::NonCanonical)?;
        withdrawn.push((namespace, *generation))?;
        let key = route_key(namespace);
        writer.delete(STATE_TABLE, &key)?;
        removed = add(removed, route_bytes(&key))?;
    }
    Ok(ControlFlow::Continue((withdrawn, removed)))
}

/// A fresh system-issued catalogue incarnation.
fn fresh_incarnation() -> Result<InputIdentity, DerivedError> {
    let mut nonce = [0; INCARNATION_BYTES];
    getrandom::fill(&mut nonce).map_err(DerivedError::Entropy)?;
    Ok(InputIdentity::from_digest(nonce))
}
