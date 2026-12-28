mod accounted_rows;
mod catalog_identity;
mod catalog_read;
mod catalog_root;
mod catalog_validation;
mod catalog_view;
mod catalog_write;
pub(crate) use catalog_write::{CatalogWrite, with_catalog_changes, with_catalog_changes_in};
mod cursor;
mod editions;
#[cfg(test)]
pub(crate) use editions::tests::item_fixture::{ItemFixture, all_kinds_candidate, item_fixture};
#[cfg(feature = "test-support")]
pub(crate) use editions::verify_attestation_rows;
pub use editions::{NamespaceMetadataSource, PayloadPageRequest};
pub(crate) use editions::{
    PartitionWitness, ReservedProductionCount, claim_page_from, confirmed_reads_equal,
    observed_attestation_matches, ordinal_page_from, prepare_candidate_catalogue,
    read_observed_attestation, visit_claim_page, visit_namespace_lifecycle_sources,
    visit_ordinal_page,
};
pub(crate) use editions::{with_metadata_source, with_metadata_source_in};
mod emission;
pub(crate) use cursor::{
    read_claims, read_element_claims, read_observations, read_owners, read_qualification,
    visit_observations,
};
pub(crate) use emission::checked_emission_failure;
pub(crate) use emission::hash_value_checked;
pub(super) use emission::{
    STORED_HASH_CHECKPOINT_BYTES, hash_stored_bytes, stored_hash_checkpoint,
    stored_hash_checkpoint_reply_bytes, stored_hash_checkpoint_with,
};
mod generation;
pub(crate) mod keys;
mod kind_counts;
mod merge;
mod namespace_header;
mod namespace_measures;
mod namespace_rows;
mod namespace_unverified;
mod opening_outcomes;
mod ordinal;
mod page;
mod prepared_range;
mod raw_resume_key;
mod read_comparison;
mod record_measure;
mod reserved_fill_sink;
#[cfg(test)]
mod row;
mod row_kind;
mod scan;
mod selected_recipes;
mod stored_measures;
pub(super) mod stored_row;
pub use stored_row::{StoredAttestationSyntax, StoredControlSyntax};
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
pub(super) mod traversal;
mod verify;
mod write_intent;
mod write_kind;

use self::accounted_rows::AccountedRows;
pub(crate) use self::catalog_identity::{CensusBudget, CensusCharges, catalog_projection};
pub(crate) use self::catalog_identity::{SoleMetadata, read_catalog_identity};
pub(crate) use self::catalog_read::CatalogRead;
pub(crate) use self::catalog_root::CatalogRoot;
pub(crate) use self::catalog_root::ReservedCatalogRoot;
pub(crate) use self::catalog_view::{read_catalog_view, read_catalog_view_in};
pub(crate) use self::generation::{
    ActiveFamilies, FamilyDirectory, Fences, ScopedFamilyDirectory, ScopedFences,
    advance_generation, baseline_is_lost, isolate_generations, namespace_generation,
    record_discarded_baselines, review_routes, scan_family_faults, scan_namespace_faults,
    selected_generation, tables_of,
};
pub use self::generation::{
    DiscardedBaselines, FamilyFault, FamilyFaultSite, FamilyIsolation, GenerationAdvance,
    IsolationCause, IsolationReport, NamespaceFencing,
};
pub(crate) use self::generation::{
    baseline_loss_bytes, baseline_loss_bytes_until, route_bytes_of, visit_routed_namespaces_until,
};
use self::generation::{create_route, remove_baseline_loss, remove_route, selected_tables};
pub(crate) use self::namespace_header::NamespaceHeader;
#[cfg(test)]
pub(crate) use self::namespace_rows::namespace_parts;
pub use self::namespace_unverified::{NamespaceUnverified, UnverifiedFigure, UnverifiedOperation};
pub(crate) use self::opening_outcomes::{OpeningOutcomes, read_opening_outcomes};
pub(crate) use self::page::{header_page, owner_page};
pub(super) use self::read_comparison::ReadComparison;
pub(crate) use self::selected_recipes::visit_selected_current_recipes;

pub(super) use self::emission::length as canonical_length;
#[cfg(test)]
pub(crate) use self::record_measure::record_length;
pub(crate) use self::record_measure::record_length_in;
#[cfg(test)]
use self::row::Row;
pub(crate) use self::row_kind::RowKind;
#[cfg(feature = "test-support")]
use self::verify::verify_catalog;
pub(crate) use self::write_intent::WriteIntent;
pub(crate) use self::write_kind::WriteKind;
use super::accounting::{add, row_shape_bytes};
#[cfg(feature = "test-support")]
use super::part_plan::PartPlan;
use super::{
    CatalogInitialization, CatalogNamespace, DERIVED_CATALOG_KEY, DERIVED_INITIALIZED_KEY,
    DERIVED_INITIALIZED_VALUE, DerivedCatalog, DerivedError, FamilyTables, INCARNATION_BYTES,
    admitted_measure, usage,
};
use crate::constants::STATE_TABLE;
use crate::schema::{
    FamilyDescriptor, FamilyGeneration, LAYOUT_CONTROL_KEY, LAYOUT_SELECTOR_KEY, LayoutControl,
    LayoutControlState, LayoutControlTag, LayoutSelector,
};
use crate::{JournalError, OpeningCheckpoint, Sequence};
use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_project_format::encode_record;
use precision_resource_bounds::{MemoryReservation, ResourceBound, ResourceBounds};
use precision_store::{StoreRead, StoreWriter, TableName};

pub(crate) fn read_catalog_if_initialized<A>(
    reader: &impl StoreRead,
    memory: &precision_resource_bounds::ScopedMemory<'_, A>,
    checkpoint: &OpeningCheckpoint<'_>,
) -> Result<std::ops::ControlFlow<(), bool>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    read_catalog_verification(reader, memory, checkpoint, &mut None, |_, _, _grant| {
        Ok(std::ops::ControlFlow::Continue(()))
    })
}

/// [`read_catalog_if_initialized`] with a consumer for resource outcomes found during verification.
///
/// # Errors
///
/// As [`read_catalog_if_initialized`].
fn read_catalog_verification<'memory, 'resources, A>(
    reader: &impl StoreRead,
    memory: &'memory precision_resource_bounds::ScopedMemory<'resources, A>,
    opening: &OpeningCheckpoint<'_>,
    invalid_root: &mut Option<crate::FamilyGeneration>,
    receive: impl FnMut(
        &[u8; keys::NAMESPACE_KEY_LEN],
        &[editions::ScopedOutcome],
        Option<(MemoryReservation<'memory, 'resources, A>, u64)>,
    ) -> Result<std::ops::ControlFlow<()>, JournalError>,
) -> Result<std::ops::ControlFlow<(), bool>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let checkpoint = &|| opening.check();
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let checked = checkpoint();
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    checked?;
    let marker = reader.get(STATE_TABLE, DERIVED_INITIALIZED_KEY)?;
    let mut found = false;
    let tables = selected_tables(reader)?;
    reader.visit(tables.catalog()?, DERIVED_CATALOG_KEY, &mut |_, _| {
        found = true;
        std::ops::ControlFlow::Break(())
    })?;
    match marker {
        None if !found => {
            ActiveFamilies::with_read_in(reader, memory, checkpoint, |families, _| {
                let mut attested = false;
                for tables in families {
                    if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
                        return Ok(std::ops::ControlFlow::Break(()));
                    }
                    reader.visit_last(tables.attestations()?, &mut |_, _| {
                        attested = true;
                        std::ops::ControlFlow::Break(())
                    })?;
                }
                if attested {
                    Err(DerivedError::MissingInitializationMarker.into())
                } else {
                    Ok(std::ops::ControlFlow::Continue(false))
                }
            })
        }
        None => Err(DerivedError::MissingInitializationMarker.into()),
        Some(marker) if marker != DERIVED_INITIALIZED_VALUE => {
            Err(DerivedError::InvalidInitializationMarker {
                actual: InputIdentity::of_content(&marker),
            }
            .into())
        }
        Some(_) => {
            let mut root_syntax_failure = false;
            let verified = catalog_validation::verify_catalogue_with_opening(
                reader,
                memory,
                opening,
                &mut root_syntax_failure,
                |_| (),
                receive,
            );
            if root_syntax_failure {
                *invalid_root = Some(tables.generation());
            }
            verified.map(|outcome| outcome.map_continue(|()| true))
        }
    }
}

pub(crate) fn initialize_catalog<A>(
    writer: &mut impl StoreWriter,
    memory: &precision_resource_bounds::ScopedMemory<'_, A>,
    checkpoint: &OpeningCheckpoint<'_>,
) -> Result<std::ops::ControlFlow<(), CatalogInitialization>, JournalError>
where
    A: precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let outcome = match read_catalog_if_initialized(writer, memory, checkpoint) {
        Ok(std::ops::ControlFlow::Continue(true)) => {
            return Ok(std::ops::ControlFlow::Continue(
                CatalogInitialization::Existing,
            ));
        }
        Ok(std::ops::ControlFlow::Continue(false)) => CatalogInitialization::Initialized,
        Ok(std::ops::ControlFlow::Break(())) => return Ok(std::ops::ControlFlow::Break(())),
        Err(cause) => return Err(cause),
    };
    let mut nonce = [0; INCARNATION_BYTES];
    getrandom::fill(&mut nonce).map_err(DerivedError::Entropy)?;
    let root = CatalogRoot {
        incarnation: InputIdentity::from_digest(nonce),
        revision: Sequence::NONE,
        namespace_count: 0,
        cumulative_bytes: baseline_loss_bytes(writer)?,
    };
    writer.put(
        selected_tables(writer)?.catalog()?,
        DERIVED_CATALOG_KEY,
        &encode_record(&root).map_err(DerivedError::from)?,
    )?;
    tracing::debug!(
        bytes = root.cumulative_bytes,
        "derived catalogue initialized"
    );
    writer.put(
        STATE_TABLE,
        DERIVED_INITIALIZED_KEY,
        DERIVED_INITIALIZED_VALUE,
    )?;
    writer.put(
        STATE_TABLE,
        LAYOUT_CONTROL_KEY,
        &LayoutControl::new(
            LayoutControlTag::FamilyLayoutImmutableNamespaceEditions,
            LayoutControlState::Initialized,
        )
        .encode(),
    )?;
    writer.put(
        STATE_TABLE,
        LAYOUT_SELECTOR_KEY,
        &LayoutSelector::first().encode(),
    )?;
    writer.put(
        STATE_TABLE,
        &FamilyDescriptor::key(FamilyGeneration::FIRST),
        &FamilyDescriptor::active(FamilyGeneration::FIRST).encode(),
    )?;
    Ok(std::ops::ControlFlow::Continue(outcome))
}

/// Reads the catalog root, then every namespace header and its item rows, and admits the result.
/// Incarnation and revision of the derived catalog, read from its root row alone.
///
/// # Errors
///
/// [`DerivedError::MissingCatalog`] when no root row exists, and the errors of the store and of the root row.
pub(crate) fn read_catalog_stamp(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
) -> Result<std::ops::ControlFlow<(), (InputIdentity, Sequence)>, JournalError> {
    Ok(read_root(reader, bounds)?.map_continue(|root| (root.incarnation, root.revision)))
}

/// Complete test-support view under the production census/hash policy.
///
/// # Errors
/// Original integrity, metadata admission or census identity refusal.
#[cfg(feature = "test-support")]
pub(crate) fn read_catalog_with_identity(
    reader: &impl StoreRead,
    selected: &precision_claims::SelectedAnalysisSet,
    bounds: &ResourceBounds,
) -> Result<std::ops::ControlFlow<(), CatalogRead>, JournalError> {
    if verify_catalog(reader, bounds)?.is_break() {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let std::ops::ControlFlow::Continue(read) =
        read_catalog_view(reader, &|_, _| PartPlan::ALL, selected, bounds)?
    else {
        return Ok(std::ops::ControlFlow::Break(()));
    };
    admit_catalog(&read.catalog, bounds)?;
    Ok(std::ops::ControlFlow::Continue(read))
}

/// Admits every namespace of the catalogue, one at a time. The namespace count and the bytes are never a reason to
/// refuse a read: they only bound what an optional write adds.
pub(crate) fn admit_catalog(
    catalog: &DerivedCatalog,
    bounds: &ResourceBounds,
) -> Result<(), DerivedError> {
    for (namespace, held) in &catalog.namespaces {
        admit_namespace(*namespace, held, bounds)?;
    }
    Ok(())
}

/// Admits one namespace: its recipe identity, its header invariants, and every part it holds.
///
/// Entry-count and pass-memory apply to one namespace at a time, so the catalogue total is bounded by
/// derived-cache-size alone. A part the catalogue left in the store is not admitted here.
fn admit_namespace(
    namespace: NamespaceId,
    held: &CatalogNamespace,
    bounds: &ResourceBounds,
) -> Result<(), DerivedError> {
    if held.recipe().namespace()? != namespace {
        return Err(DerivedError::Capability { namespace });
    }
    if *held.state() == super::NamespaceState::Current {
        if held.read_revision().is_none() {
            return Err(DerivedError::MissingExecutionView { namespace });
        }
        if held.header().mapping.is_none() {
            return Err(DerivedError::MissingQualification { namespace });
        }
    }
    if let Some(claims) = held.claims.loaded() {
        if !claims
            .iter()
            .map(precision_claims::Claim::id)
            .is_sorted_by(|first, second| first < second)
        {
            return Err(DerivedError::NonCanonical);
        }
        for claim in claims {
            claim
                .content()
                .admit_dependencies(bounds)
                .map_err(|source| DerivedError::ClaimAdmission {
                    claim: claim.id(),
                    source,
                })?;
        }
    }
    if let Some(measure) = admitted_measure(held) {
        bounds.check(ResourceBound::EntryCount, measure.entries)?;
        bounds.check(ResourceBound::PassMemory, measure.memory)?;
    }
    Ok(())
}

/// Judges the write against the figures measured before and after it: an optional write that grows the catalogue past
/// its ceiling is declined and logged with every figure.
fn admit_write(
    intent: WriteIntent,
    bounds: &ResourceBounds,
    before: &usage::Measures,
    after: &usage::Measures,
) -> Result<(), DerivedError> {
    tracing::debug!(
        kind = ?intent.kind,
        namespaces_before = before.namespaces,
        namespaces_after = after.namespaces,
        bytes_before = before.bytes,
        bytes_after = after.bytes,
        lifecycle_before = before.lifecycle,
        lifecycle_after = after.lifecycle,
        reserve_before = before.reserve,
        reserve_after = after.reserve,
        "derived catalogue measured"
    );
    if intent.kind != WriteKind::Optional {
        return usage::admit_required(before, after);
    }
    usage::admit_growth(bounds, before, after).inspect_err(|refusal| {
        tracing::warn!(
            namespaces_before = before.namespaces,
            namespaces_after = after.namespaces,
            bytes_before = before.bytes,
            bytes_after = after.bytes,
            lifecycle_before = before.lifecycle,
            lifecycle_after = after.lifecycle,
            reserve_before = before.reserve,
            reserve_after = after.reserve,
            limit_bytes = bounds.limit(ResourceBound::DerivedCacheSize),
            limit_namespaces = bounds.limit(ResourceBound::DerivedCacheCount),
            ?refusal,
            "optional derived catalogue growth declined"
        );
    })
}

/// The root row as stored in the catalog table of the selected family, `None` before the catalogue is initialized.
///
/// # Errors
/// Named root-memory admission, canonical source validation and store failures.
pub(crate) fn stored_root(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
) -> Result<std::ops::ControlFlow<(), Option<CatalogRoot>>, JournalError> {
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let mut root = None;
    let visited = reader.visit(
        selected_tables(reader)?.catalog()?,
        DERIVED_CATALOG_KEY,
        &mut |_, bytes| {
            root = Some(CatalogRoot::decode(bytes, bounds));
            std::ops::ControlFlow::Break(())
        },
    );
    match root {
        Some(Err(error)) => Err(error.into()),
        Some(Ok(std::ops::ControlFlow::Break(()))) => Ok(std::ops::ControlFlow::Break(())),
        Some(Ok(std::ops::ControlFlow::Continue(root))) => {
            visited?;
            Ok(std::ops::ControlFlow::Continue(Some(root)))
        }
        None => {
            visited?;
            Ok(std::ops::ControlFlow::Continue(None))
        }
    }
}

/// The root row of an initialized catalogue: one row, read without any namespace row.
///
/// # Errors
///
/// [`DerivedError::MissingCatalog`] before initialization, and the root's own decode refusal.
pub(crate) fn read_root(
    reader: &impl StoreRead,
    bounds: &ResourceBounds,
) -> Result<std::ops::ControlFlow<(), CatalogRoot>, JournalError> {
    match stored_root(reader, bounds)? {
        std::ops::ControlFlow::Break(()) => Ok(std::ops::ControlFlow::Break(())),
        std::ops::ControlFlow::Continue(root) => root
            .map(std::ops::ControlFlow::Continue)
            .ok_or_else(|| DerivedError::MissingCatalog.into()),
    }
}

pub(crate) fn advance(catalog: &mut DerivedCatalog) -> Result<(), DerivedError> {
    catalog.revision = catalog
        .revision
        .next()
        .ok_or(DerivedError::RevisionExhausted)?;
    Ok(())
}

/// Refuses a table whose row count differs from the count the namespace headers account for; returns its bytes.
fn check_row_count(
    reader: &impl StoreRead,
    table: TableName<'_>,
    expected: u64,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
) -> Result<std::ops::ControlFlow<(), u64>, JournalError> {
    use std::ops::ControlFlow;

    let mut actual: u64 = 0;
    let mut bytes: u64 = 0;
    let visited = traversal::visit_borrowed_prefix(reader, table, &[], |key, value| {
        if crate::derived::checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        actual = actual.saturating_add(1);
        bytes = add(bytes, row_shape_bytes(key, value.len()))?;
        Ok(ControlFlow::Continue(()))
    })?;
    if visited.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if actual == expected {
        Ok(ControlFlow::Continue(bytes))
    } else {
        Err(DerivedError::IndexRowCountMismatch {
            table: table.as_str().to_owned(),
            expected,
            actual,
        }
        .into())
    }
}
