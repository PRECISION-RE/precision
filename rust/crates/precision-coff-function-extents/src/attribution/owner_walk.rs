use std::collections::BTreeSet;

use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffSectionOffset};
use precision_coff_flow::{CoffFlowEdgeKind, CoffRootedFlow, walk_coff_section};
use precision_decoder::Decoder;
use precision_pass_host::PassBudget;

use crate::CoffExtentError;

/// The valid span of one owner in its section, with the stops and declared entries that bound it.
pub(super) struct OwnerSpan<'a> {
    /// Original one-based section that holds the owner.
    pub(super) section: SectionIndex,
    /// Section offset of the owner's declared entry, where its walk begins.
    pub(super) entry: CoffSectionOffset,
    /// Section offset where the owner's span begins.
    pub(super) start: u64,
    /// Section offset just past the owner's span.
    pub(super) end: u64,
    /// Entries of other declared roots outside the span, where the owner's walk stops.
    pub(super) stops: &'a BTreeSet<CoffSectionOffset>,
    /// Entries of every declared root of the section, which never become secondary entries.
    pub(super) declared: &'a BTreeSet<CoffSectionOffset>,
    /// Entries of the declared roots nested in the span, walked from the start as secondary entries of the owner.
    pub(super) nested: &'a BTreeSet<CoffSectionOffset>,
}

/// Walks one owner from its entry, then from every same-section call destination inside its span, until none is new.
///
/// A call destination inside the span is a secondary entry of the owner, never a root of its own.
///
/// # Errors
/// Traversal or budget refusal of the whole material.
pub(super) fn walk_owner<'source, 'data, 'decoder>(
    material: &'source CoffMaterial<'data>,
    decoder: &'decoder dyn Decoder,
    span: &OwnerSpan<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<CoffRootedFlow<'source, 'data, 'decoder>, CoffExtentError> {
    let mut secondary = span.nested.clone();
    loop {
        let flow = walk_coff_section()
            .material(material)
            .decoder(decoder)
            .section(span.section)
            .entry(span.entry)
            .stops(span.stops.clone())
            .extra_entries(secondary.clone())
            .budget(budget)
            .call()?;
        let discovered: BTreeSet<CoffSectionOffset> = flow
            .edges
            .iter()
            .filter(|edge| edge.kind == CoffFlowEdgeKind::Call)
            .filter_map(|edge| u32::try_from(edge.target).ok().map(CoffSectionOffset::new))
            .filter(|target| {
                let value = u64::from(target.get());
                value >= span.start
                    && value < span.end
                    && !flow.attempted.contains(target)
                    && !span.declared.contains(target)
                    && !span.stops.contains(target)
            })
            .collect();
        if discovered.is_empty() {
            return Ok(flow);
        }
        secondary.extend(discovered);
    }
}
