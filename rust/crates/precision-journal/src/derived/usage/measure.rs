use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_store::StoreRead;
use std::ops::ControlFlow;

use super::super::DerivedError;
use super::super::accounting::add;
use super::super::storage::{
    Fences, ReservedProductionCount, ScopedFamilyDirectory, baseline_loss_bytes_until,
    route_bytes_of,
};
use super::catalog_usage::CatalogUsage;
use super::controls::{attestation_bytes, layout_bytes};
use super::envelope::Envelope;
use super::header_lifecycle::{HeaderLifecycle, visit_header_lifecycles};
use crate::JournalError;

/// The figures of the stored catalogue.
/// A nested source stop returns `ControlFlow::Break` without figures.
///
/// # Errors
///
/// The refusals of the root, route, header, attestation and control reads, and the checked arithmetic.
pub(crate) fn measure(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
) -> Result<ControlFlow<(), CatalogUsage>, JournalError> {
    if crate::derived::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let memory = ScopedMemory::new(bounds);
    let ControlFlow::Continue(root) =
        super::super::storage::ReservedCatalogRoot::read_usage(reader, &memory)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let mut census_checkpoint = crate::derived::projection_entry;
    let ControlFlow::Continue(held_directory) =
        ScopedFamilyDirectory::read(reader, &memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let directory = held_directory.view();
    // TODO: Inherit the enclosing cumulative byte/work/deadline checkpoint and complete caller residency.
    let ControlFlow::Continue(inventory) =
        ReservedProductionCount::read(reader, &directory, &memory, &mut || Ok(()))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let envelope = Envelope::new()?;
    let ControlFlow::Continue(HeaderUsage {
        routed,
        route_row_bytes,
        lifecycle,
        reserve,
        excess,
        routed_headers,
    }) = measure_headers(reader, &directory, &memory, &envelope, root.namespace_count)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let mut physical_payload = 0;
    for generation in directory.generations() {
        let ControlFlow::Continue(bytes) =
            super::physical::family_row_bytes(reader, generation, &memory, &mut census_checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        physical_payload = add(physical_payload, bytes)?;
    }
    let ControlFlow::Continue(loss_bytes) =
        baseline_loss_bytes_until(reader, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(fence_bytes) =
        Fences::count_bytes_until(reader, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let control_records = add(add(route_row_bytes, loss_bytes)?, fence_bytes)?;
    let cumulative = add(physical_payload, control_records)?;
    if cumulative != root.cumulative_bytes {
        return Err(DerivedError::CumulativeBytesMismatch {
            expected: root.cumulative_bytes,
            actual: cumulative,
        }
        .into());
    }
    let namespace_bytes = physical_payload
        .checked_sub(inventory.control_bytes())
        .ok_or(DerivedError::AccountingOverflow {
            current: physical_payload,
            additional: inventory.control_bytes(),
        })?;
    let controls = add(control_records, inventory.control_bytes())?;
    let accounted_headers = add(routed_headers, inventory.sealed_count())?;
    let invalid_headers = inventory.count().checked_sub(accounted_headers).ok_or(
        DerivedError::AccountingOverflow {
            current: inventory.count(),
            additional: accounted_headers,
        },
    )?;
    let ControlFlow::Continue(attestation_bytes) =
        attestation_bytes(reader, &directory, &memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let ControlFlow::Continue(layout_bytes) =
        layout_bytes(reader, &directory, &memory, &mut census_checkpoint)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    Ok(ControlFlow::Continue(CatalogUsage {
        namespaces: routed,
        physical_headers: inventory.count(),
        historical_headers: inventory.sealed_count(),
        invalid_headers,
        namespace_bytes,
        attestation_bytes,
        control_bytes: add(add(controls, root.row_bytes)?, layout_bytes)?,
        lifecycle_bytes: add(lifecycle, root.variable_bytes)?,
        reserved_lifecycle_bytes: add(reserve, envelope.root())?,
        out_of_envelope_bytes: excess,
    }))
}

struct HeaderUsage {
    routed: u64,
    route_row_bytes: u64,
    lifecycle: u64,
    reserve: u64,
    excess: u64,
    routed_headers: u64,
}

fn measure_headers(
    reader: &impl StoreRead,
    directory: &super::super::storage::FamilyDirectory<
        impl AsRef<[crate::schema::FamilyDescriptor]>,
    >,
    memory: &ScopedMemory<'_, ResourceBounds>,
    envelope: &Envelope,
    namespace_count: u64,
) -> Result<ControlFlow<(), HeaderUsage>, JournalError> {
    let mut route_row_bytes: u64 = 0;
    let mut lifecycle: u64 = 0;
    let mut reserve: u64 = 0;
    let mut excess: u64 = 0;
    let mut routed_headers = 0;
    let routed = visit_header_lifecycles(
        reader,
        directory,
        memory,
        &|| Ok(()),
        |namespace, tables, projected| {
            route_row_bytes = add(route_row_bytes, route_bytes_of(namespace))?;
            let ControlFlow::Continue(count) =
                ReservedProductionCount::read_namespace(reader, tables, namespace, memory, || {
                    Ok(())
                })?
            else {
                return Ok(ControlFlow::Break(()));
            };
            routed_headers = add(routed_headers, count.count())?;
            // A header the pass memory cannot validate has no state slot to count: its whole row stays in the output, and no
            // reserve is set aside for it.
            let Some(header) = HeaderLifecycle::verified(namespace, projected)? else {
                return Ok(ControlFlow::Continue(()));
            };
            lifecycle = add(lifecycle, header.slot)?;
            let figure = envelope.figure_from_slots(
                header.slot,
                header.unavailable_producer,
                namespace_count,
            )?;
            reserve = add(reserve, figure.effective())?;
            excess = add(excess, figure.excess())?;
            Ok(ControlFlow::Continue(()))
        },
    )?;
    let ControlFlow::Continue(routed) = routed else {
        return Ok(ControlFlow::Break(()));
    };
    Ok(ControlFlow::Continue(HeaderUsage {
        routed,
        route_row_bytes,
        lifecycle,
        reserve,
        excess,
        routed_headers,
    }))
}
