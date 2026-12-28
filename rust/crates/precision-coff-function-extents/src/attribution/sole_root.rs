use std::collections::BTreeSet;

use object::{LittleEndian, SectionIndex};
use precision_binary_model::{FileOffset, StageAddress, StageRange};
use precision_claims::FunctionBody;
use precision_coff::{CoffMaterial, CoffSectionBacking, CoffSectionOffset};
use precision_coff_flow::CoffRootedFlow;
use precision_decoder::Decoder;
use precision_pass_host::PassBudget;

use super::exit_evidence::exit_evidence;
use super::incoming_references::{incoming_references, unreached_reference_targets};
use super::mutable_tables::mutable_table_causes;
use super::owner_walk::{OwnerSpan, walk_owner};
use super::root_proof::RootProof;
use super::walk_causes::walk_causes;
use crate::classification::byte_classes::{claimed_offsets, classify, table_evidence, walk_ranges};
use crate::declaration::CoffFunctionDeclaration;
use crate::exception_entries::secondary_entries::walk_exception_entries;
use crate::witness::walk_relations::walk_relations;
use crate::{
    CoffByteClass, CoffByteClassRange, CoffExtentCause, CoffExtentError, CoffExtentVerdict,
    CoffTableEvidence, CoffWitnessRelation,
};

/// The sole-root proof of one declared root: its whole section is its body, when nothing refuses it.
///
/// Conflicts and unreached address references refuse the proof.
/// Unresolved transfers and tables only limit coverage, and are reported beside the body.
pub(super) fn sole_root_verdict(
    material: &CoffMaterial<'_>,
    decoder: &dyn Decoder,
    declaration: &CoffFunctionDeclaration,
    associated: &[SectionIndex],
    nested: &BTreeSet<CoffSectionOffset>,
    budget: &mut PassBudget<'_>,
) -> Result<RootProof, CoffExtentError> {
    let Some(section) = material.section(declaration.section, budget)? else {
        return Ok(RootProof::without_walks(CoffExtentVerdict::unwalked(vec![
            CoffExtentCause::UnbackedSection,
        ])));
    };
    let mut causes = Vec::new();
    if !section
        .header
        .characteristics
        .get(LittleEndian)
        .contains(object::pe::IMAGE_SCN_MEM_EXECUTE)
    {
        causes.push(CoffExtentCause::NonExecutableSection);
    }
    let CoffSectionBacking::Backed { bytes, .. } = section.backing else {
        causes.push(CoffExtentCause::UnbackedSection);
        return Ok(RootProof::without_walks(CoffExtentVerdict::unwalked(
            causes,
        )));
    };
    if bytes.is_empty() {
        causes.push(CoffExtentCause::EmptySection);
    }
    if !causes.is_empty() {
        return Ok(RootProof::without_walks(CoffExtentVerdict::unwalked(
            causes,
        )));
    }
    let flow = sole_root_walk(
        material,
        decoder,
        declaration,
        nested,
        u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        budget,
    )?;
    let root_walk = walk_causes(&flow);
    let exceptions = walk_exception_entries(
        material,
        decoder,
        declaration,
        associated,
        &BTreeSet::new(),
        budget,
    )?;
    let mut reached: BTreeSet<CoffSectionOffset> = flow.instructions.keys().copied().collect();
    reached.insert(declaration.entry);
    reached.extend(exceptions.reached.iter().copied());
    reached.extend(claimed_offsets(&flow, declaration.section));
    let mut relations = walk_relations(&flow);
    relations.extend(
        nested
            .iter()
            .map(|&entry| CoffWitnessRelation::NestedEntry { entry }),
    );
    relations.extend(exceptions.relations);
    let incoming = incoming_references(material, declaration, &reached, budget)?;
    let exits = exit_evidence(&flow);
    let mut conflicts = root_walk.conflicts;
    conflicts.extend(exceptions.causes.conflicts);
    let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let (classes, tables) = sole_root_evidence(
        &flow,
        &exceptions.ranges,
        declaration.section,
        length,
        &unreached_reference_targets(&incoming.evidence),
    );
    let mut lower_bound = root_walk.lower_bound;
    lower_bound.extend(exceptions.causes.lower_bound);
    lower_bound.extend(mutable_table_causes(material, &flow, budget)?);
    let mut blocking = causes;
    blocking.extend(conflicts);
    blocking.extend(incoming.causes);
    if !blocking.is_empty() {
        blocking.extend(lower_bound);
        return Ok(RootProof {
            verdict: CoffExtentVerdict::Unqualified {
                causes: blocking,
                classes,
                tables,
                references: incoming.evidence,
                exits,
            },
            relations,
        });
    }
    let body = whole_section_body(section.header.pointer_to_raw_data.get(LittleEndian), length)?;
    Ok(RootProof {
        verdict: CoffExtentVerdict::Qualified {
            body,
            lower_bound,
            classes,
            tables,
            references: incoming.evidence,
            exits,
        },
        relations,
    })
}

/// The body of a sole root: its whole section, which starts at the raw pointer of its header.
fn whole_section_body(raw_pointer: u32, length: u64) -> Result<FunctionBody, CoffExtentError> {
    let range = StageRange::new(
        StageAddress::FileImage(FileOffset::new(u64::from(raw_pointer))),
        length,
    )?;
    Ok(FunctionBody::new(vec![range])?)
}

/// The byte classes and table evidence of a sole root, over its whole section.
fn sole_root_evidence(
    flow: &CoffRootedFlow<'_, '_, '_>,
    exception_ranges: &[(CoffSectionOffset, u64)],
    section: SectionIndex,
    length: u64,
    data_references: &[u64],
) -> (Vec<CoffByteClassRange>, Vec<CoffTableEvidence>) {
    let classes = classify(
        (0, length),
        exception_ranges,
        &walk_ranges(flow, section),
        data_references,
        CoffByteClass::Padding,
    );
    (classes, table_evidence(flow))
}

/// The walk of a sole root: its entry, its secondary entries and its whole section as the span.
fn sole_root_walk<'source, 'data, 'decoder>(
    material: &'source CoffMaterial<'data>,
    decoder: &'decoder dyn Decoder,
    declaration: &CoffFunctionDeclaration,
    nested: &BTreeSet<CoffSectionOffset>,
    length: u64,
    budget: &mut PassBudget<'_>,
) -> Result<CoffRootedFlow<'source, 'data, 'decoder>, CoffExtentError> {
    let declared = BTreeSet::from([declaration.entry]);
    let stops = BTreeSet::new();
    walk_owner(
        material,
        decoder,
        &OwnerSpan {
            section: declaration.section,
            entry: declaration.entry,
            start: 0,
            end: length,
            stops: &stops,
            declared: &declared,
            nested,
        },
        budget,
    )
}
