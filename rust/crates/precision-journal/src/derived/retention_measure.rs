//! The measures a namespace is retained under: how many entries it holds and how many bytes its item rows are stored in.
//!
//! The header of a namespace records both numbers, so the admission at write, the load-skip of a lowered bound, the
//! hold and the status projection all read them from one place and judge one bound in one unit. The open compares the
//! entry counts and the memory with the walk of the item rows, and the byte total exactly unless a claim row is too long
//! to decode, whose element row is then not known: the byte total is then only held to be at least what the walk
//! measured, and the summary projects it as not verified; a header the open has not compared is not a verified figure.

use precision_resource_bounds::{ResourceBound, ResourceBounds};

use super::storage::NamespaceHeader;
use super::{CatalogNamespace, RetentionLimit};

/// Entry count and stored memory of one namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RetentionMeasure {
    /// Claims plus read observations held.
    pub(crate) entries: u64,
    /// Sum of the stored value lengths of the item rows.
    pub(crate) memory: u64,
}

impl RetentionMeasure {
    /// Retention units from claim/read counts and stored item value bytes.
    pub(crate) fn of_parts(claims: u64, reads: u64, memory: u64) -> Self {
        Self {
            entries: claims.saturating_add(reads),
            memory,
        }
    }
}

/// The retention measure admission judges for `held`, `None` when `held` does not carry its content: a namespace the
/// catalogue left in the store is unchanged by a write and is not admitted again.
pub(crate) fn admitted_measure(held: &CatalogNamespace) -> Option<RetentionMeasure> {
    (held.claims.loaded().is_some() && held.reads.loaded().is_some())
        .then(|| header_measure(held.header()))
}

/// The retention measure a namespace's header records.
pub(crate) fn header_measure(header: &NamespaceHeader) -> RetentionMeasure {
    RetentionMeasure::of_parts(header.counts.claims, header.counts.reads, header.memory)
}

/// The per-namespace bound `header` exceeds under `bounds`, the entry count first.
pub(crate) fn exceeded_limit(
    header: &NamespaceHeader,
    bounds: &ResourceBounds,
) -> Option<RetentionLimit> {
    exceeded_measure(header_measure(header), bounds)
}

/// The per-namespace bound a fixed retention measure exceeds, entry count first.
pub(crate) fn exceeded_measure(
    measure: RetentionMeasure,
    bounds: &ResourceBounds,
) -> Option<RetentionLimit> {
    if measure.entries > bounds.limit(ResourceBound::EntryCount) {
        Some(RetentionLimit::EntryCount)
    } else if measure.memory > bounds.limit(ResourceBound::PassMemory) {
        Some(RetentionLimit::PassMemory)
    } else {
        None
    }
}

/// A retained namespace the bounds in force no longer admit: the bound it exceeds, that bound's limit and the size the
/// namespace holds in that bound's unit.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, precision_wire_model_derive::WireModel,
)]
#[wire(view = RetentionHoldView)]
pub struct RetentionHold {
    /// The bound the namespace exceeds.
    pub limit: RetentionLimit,
    /// The limit of that bound under the bounds in force.
    pub limit_value: u64,
    /// What the namespace retains, in the unit of that bound: entries for the entry count, stored value bytes of
    /// the item rows for the pass memory.
    pub measure: u64,
}

/// The hold `header` is under when read with `bounds`, `None` when the bounds admit it.
pub(crate) fn hold_of(header: &NamespaceHeader, bounds: &ResourceBounds) -> Option<RetentionHold> {
    let limit = exceeded_limit(header, bounds)?;
    Some(hold_for_header(header, limit, bounds))
}

pub(crate) fn hold_for_header(
    header: &NamespaceHeader,
    limit: RetentionLimit,
    bounds: &ResourceBounds,
) -> RetentionHold {
    hold_for_measure(header_measure(header), limit, bounds)
}

pub(crate) fn hold_for_measure(
    measured: RetentionMeasure,
    limit: RetentionLimit,
    bounds: &ResourceBounds,
) -> RetentionHold {
    RetentionHold {
        limit,
        limit_value: bounds.limit(limit.bound()),
        measure: measure_value(measured, limit),
    }
}

/// What `header` retains in the unit of `limit`: entries for the entry count, stored value bytes of the item rows for the pass
/// memory.
pub(crate) fn measure_in(header: &NamespaceHeader, limit: RetentionLimit) -> u64 {
    measure_value(header_measure(header), limit)
}

fn measure_value(measured: RetentionMeasure, limit: RetentionLimit) -> u64 {
    match limit {
        RetentionLimit::EntryCount => measured.entries,
        RetentionLimit::PassMemory => measured.memory,
    }
}
