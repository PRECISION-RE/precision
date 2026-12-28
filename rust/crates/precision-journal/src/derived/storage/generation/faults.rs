//! Structural faults of the active families: rows no key grammar of a family spells, and a root that does not read.
//!
//! Such a row names no namespace, so the damage cannot be assigned to one namespace's partition. Only the family that
//! holds it is known, which is the unit the generation owner can seal.

use std::cell::Cell;
use std::convert::Infallible;
use std::ops::ControlFlow;

use precision_resource_bounds::{ResourceAdmission, ScopedMemory};
use precision_store::{StoreRead, TableName};

use super::{ActiveFamilies, is_fenced, selected_generation};
use crate::JournalError;
use crate::constants::STATE_TABLE;
use crate::derived::storage::prepared_range::{PreparedRow, visit_raw_shapes};
use crate::derived::storage::raw_resume_key::INLINE_BYTES;
use crate::derived::storage::{cursor, keys};
use crate::derived::{
    DERIVED_INITIALIZED_KEY, DERIVED_INITIALIZED_VALUE, IsolationBuffer, IsolationItems,
};
use crate::schema::{FamilyGeneration, NamespaceFence};

/// Where in a family a structural fault was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FamilyFaultSite {
    /// The catalogue root of the selected family does not read: it is absent or does not decode.
    Root,
    /// A metadata key identifies neither a logical control nor a complete production.
    HeaderKey,
    /// An item key does not identify a complete production, kind and item.
    ItemKey,
    /// An owner key does not identify a claim and its complete production.
    OwnerKey,
    /// An element key does not identify a length-prefixed element, complete production and claim.
    ElementKey,
    /// An attestation key does not identify a complete immutable production.
    AttestationKey,
}
/// One structural fault of an active family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FamilyFault {
    /// The family that holds the faulty rows.
    pub generation: FamilyGeneration,
    /// The table or record the faulty rows belong to.
    pub site: FamilyFaultSite,
    /// How many rows are faulty; one for a root.
    pub rows: u64,
}

/// Every structural fault of every active family, in generation order and then site order.
///
/// A fault is only a row whose key no grammar of the family spells, or a selected family whose root does not read.
/// A row whose key does name a namespace but whose content is wrong is damage of that namespace and is not listed.
///
/// # Errors
///
/// Resource and store failures remain errors; established root decoding damage is a fault.
pub(crate) fn scan_family_faults<A>(
    reader: &impl StoreRead,
    memory: &precision_resource_bounds::ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), IsolationItems<FamilyFault>>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
{
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let families = ActiveFamilies::read(reader)?;
    let selected = selected_generation(reader)?;
    let mut faults = IsolationBuffer::new(memory);
    for tables in &families {
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let generation = tables.generation();
        if generation == selected {
            let ControlFlow::Continue(fault) = root_fault(reader, memory, checkpoint)? else {
                return Ok(ControlFlow::Break(()));
            };
            if fault {
                faults.push(FamilyFault {
                    generation,
                    site: FamilyFaultSite::Root,
                    rows: 1,
                })?;
            }
        }
        let grammars = [
            (
                FamilyFaultSite::HeaderKey,
                tables.namespaces()?,
                keys::is_header_key as KeyGrammar,
            ),
            (
                FamilyFaultSite::ItemKey,
                tables.items()?,
                keys::is_item_key as KeyGrammar,
            ),
            (
                FamilyFaultSite::OwnerKey,
                tables.owners()?,
                keys::is_owner_key as KeyGrammar,
            ),
            (
                FamilyFaultSite::ElementKey,
                tables.elements()?,
                keys::is_element_key as KeyGrammar,
            ),
        ];
        for (site, table, spelled) in grammars {
            let mut rows: u64 = 0;
            let mut oversized: u64 = 0;
            let walked = visit_raw_shapes::<_, Infallible, _>(
                reader,
                table,
                memory,
                checkpoint,
                |key, _| {
                    let malformed = !spelled(key);
                    if key.len() > INLINE_BYTES {
                        oversized = oversized.saturating_add(u64::from(malformed));
                        Ok(PreparedRow::SkipRow)
                    } else {
                        Ok(PreparedRow::Deliver(malformed))
                    }
                },
                |_, malformed| {
                    rows = rows.saturating_add(u64::from(malformed));
                    Ok(ControlFlow::Continue(()))
                },
            )?;
            if walked.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            rows = rows.saturating_add(oversized);
            if rows > 0 {
                faults.push(FamilyFault {
                    generation,
                    site,
                    rows,
                })?;
            }
        }
        let ControlFlow::Continue(rows) = count_attestation_faults(
            reader,
            tables.attestations()?,
            generation,
            memory,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if rows > 0 {
            faults.push(FamilyFault {
                generation,
                site: FamilyFaultSite::AttestationKey,
                rows,
            })?;
        }
    }
    faults.into_owned().map(ControlFlow::Continue)
}

fn count_attestation_faults<A>(
    reader: &impl StoreRead,
    table: TableName<'_>,
    generation: FamilyGeneration,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), u64>, JournalError>
where
    A: ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
{
    let stable = reader.has_stable_read_view();
    let fence = Cell::new(None);
    let mut rows: u64 = 0;
    let walked = visit_raw_shapes::<_, (), _>(
        reader,
        table,
        memory,
        checkpoint,
        |key, _| {
            let Some(prefix) = key.get(..keys::NAMESPACE_KEY_LEN).filter(|_| stable) else {
                return Ok(PreparedRow::Deliver(None));
            };
            let namespace = cursor::namespace_of_key(prefix)?;
            match fence.get() {
                Some((checked, true)) if checked == namespace => {
                    Ok(PreparedRow::SkipPrefix(keys::NAMESPACE_KEY_LEN))
                }
                Some((checked, false)) if checked == namespace => Ok(PreparedRow::Deliver(None)),
                _ => Ok(PreparedRow::VisitPrefix {
                    length: keys::NAMESPACE_KEY_LEN,
                    value: Some(namespace),
                }),
            }
        },
        |key, visit| {
            let namespace_to_check = if stable {
                visit
            } else {
                key.get(..keys::NAMESPACE_KEY_LEN)
                    .map(cursor::namespace_of_key)
                    .transpose()?
            };
            if let Some(namespace) = namespace_to_check {
                let key_frame = memory.reserve(NamespaceFence::KEY_BYTES as u64);
                if crate::derived::projection_entry()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let _key = key_frame.map_err(Into::<crate::DerivedError>::into)?;
                let fenced = is_fenced(reader, namespace, generation)?;
                if stable {
                    fence.set(Some((namespace, fenced)));
                    return Ok(ControlFlow::Continue(()));
                }
                if fenced {
                    return Ok(ControlFlow::Continue(()));
                }
            }
            if !keys::is_attestation_key(key) {
                rows = rows.saturating_add(1);
            }
            Ok(ControlFlow::Continue(()))
        },
    )?;
    if matches!(walked, ControlFlow::Continue(ControlFlow::Continue(()))) {
        Ok(ControlFlow::Continue(rows))
    } else {
        Ok(ControlFlow::Break(()))
    }
}

/// Whether the key of a row is spelled by the grammar of its table.
type KeyGrammar = fn(&[u8]) -> bool;

/// Whether the selected family holds a root fault: the catalogue root is absent or does not decode while the
/// initialization marker is intact.
///
/// The marker is the second record that says the catalogue exists. A root that does not read next to a marker that
/// does not either leaves no record to say what the catalogue was, so that case is a refusal and not a fault.
fn root_fault<A>(
    reader: &impl StoreRead,
    memory: &precision_resource_bounds::ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<ControlFlow<(), bool>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
{
    let checkpoint_refused = std::cell::Cell::new(false);
    let checkpoint_frame = memory.reserve(size_of_val(&checkpoint_refused) as u64);
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _checkpoint_frame = checkpoint_frame.map_err(Into::<crate::DerivedError>::into)?;
    let outcome = crate::derived::storage::catalog_root::ReservedCatalogRoot::read_stored_checked(
        reader,
        memory,
        &|| {
            let result = checkpoint();
            if result.is_err() {
                checkpoint_refused.set(true);
            }
            result
        },
    );
    if checkpoint_refused.get() {
        return crate::derived::refused_inspection(outcome);
    }
    let readable = match outcome {
        Ok(ControlFlow::Continue(_root)) => true,
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(refusal) if super::super::catalog_root::is_stored_root_syntax_failure(&refusal) => {
            false
        }
        Err(JournalError::Derived(refusal)) if !refusal.prevents_damage_attribution() => false,
        Err(other) => return Err(other),
    };
    if readable {
        return Ok(ControlFlow::Continue(false));
    }
    let mut intact = false;
    reader.visit(STATE_TABLE, DERIVED_INITIALIZED_KEY, &mut |_, marker| {
        intact = marker == DERIVED_INITIALIZED_VALUE;
        ControlFlow::Break(())
    })?;
    Ok(ControlFlow::Continue(intact))
}
