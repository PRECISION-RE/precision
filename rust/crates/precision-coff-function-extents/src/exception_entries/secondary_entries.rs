use std::collections::BTreeSet;

use precision_coff::{
    CoffMaterial, CoffRelocationTarget, CoffRelocationTargetError, CoffSectionOffset,
};
use precision_coff_flow::walk_coff_section;
use precision_decoder::Decoder;
use precision_pass_host::PassBudget;

use super::scope_tables::scope_tables;
use crate::attribution::walk_causes::{WalkCauses, walk_causes};
use crate::classification::is_address_reference;
use crate::constants::DEBUG_SECTION_PREFIX;
use crate::declaration::CoffFunctionDeclaration;
use crate::witness::walk_relations::walk_relations;
use crate::{CoffExtentCause, CoffExtentError};

/// What the exception entries of one root reach, and the facts their walks leave unresolved.
#[derive(Debug, Default)]
pub(crate) struct ExceptionWalks {
    /// Section offsets reached by the secondary walks, each entry included.
    pub(crate) reached: BTreeSet<CoffSectionOffset>,
    /// Each reached instruction with its byte length, for the body of the owning root.
    pub(crate) ranges: Vec<(CoffSectionOffset, u64)>,
    /// Relations of the secondary walks that the witness lists.
    pub(crate) relations: Vec<crate::CoffWitnessRelation>,
    /// Conflicts and coverage limits of the secondary walks.
    pub(crate) causes: WalkCauses,
}

/// Walks each exception entry of the declared root as a secondary entry of that root.
///
/// The filter and handler targets of the root's decoded scope tables are its exception entries.
/// The SEH3, SEH4 and `FuncInfo` tables all count.
/// An associated reference that a decoded table does not name is a disagreement.
/// A reference in an associated section without a decoded table is read by the broad rule and reported as unverified.
pub(crate) fn walk_exception_entries(
    material: &CoffMaterial<'_>,
    decoder: &dyn Decoder,
    declaration: &CoffFunctionDeclaration,
    associated: &[object::SectionIndex],
    stops: &BTreeSet<CoffSectionOffset>,
    budget: &mut PassBudget<'_>,
) -> Result<ExceptionWalks, CoffExtentError> {
    let typed = scope_tables(material, declaration, associated, budget)?;
    let mut walks = ExceptionWalks::default();
    walks
        .causes
        .lower_bound
        .extend(typed.causes.iter().cloned());
    let mut destinations: BTreeSet<CoffSectionOffset> = typed.entries.clone();
    let mut unverified: BTreeSet<usize> = BTreeSet::new();
    for &source in associated {
        if material
            .section(source, budget)?
            .is_some_and(|section| section.name.starts_with(DEBUG_SECTION_PREFIX))
        {
            continue;
        }
        for record in material.section_relocations(source, budget)? {
            if !is_address_reference(&record) {
                continue;
            }
            let destination = match material.relocation_target(&record, budget) {
                Ok(CoffRelocationTarget::SectionOffset { section, offset })
                    if section == declaration.section =>
                {
                    offset
                }
                Err(CoffRelocationTargetError::Read(source_error)) => {
                    return Err(CoffExtentError::Source(source_error));
                }
                _ => continue,
            };
            if destination == declaration.entry {
                continue;
            }
            if typed.decoded.contains(&source.0) {
                if !typed.entries.contains(&destination) {
                    walks
                        .causes
                        .lower_bound
                        .push(CoffExtentCause::ExceptionEntryDisagreement {
                            source,
                            ordinal: record.ordinal,
                            target: destination,
                        });
                }
            } else {
                destinations.insert(destination);
                unverified.insert(source.0);
            }
        }
    }
    for source in unverified {
        walks
            .causes
            .lower_bound
            .push(CoffExtentCause::UnverifiedExceptionEntry {
                source: object::SectionIndex(source),
            });
    }
    for destination in destinations {
        if destination == declaration.entry {
            continue;
        }
        let flow = walk_coff_section()
            .material(material)
            .decoder(decoder)
            .section(declaration.section)
            .entry(destination)
            .stops(stops.clone())
            .budget(budget)
            .call()?;
        walks.reached.extend(flow.instructions.keys().copied());
        walks
            .ranges
            .extend(flow.instructions.iter().map(|(offset, instruction)| {
                (
                    *offset,
                    u64::try_from(instruction.bytes.len()).unwrap_or(u64::MAX),
                )
            }));
        walks.causes.absorb(walk_causes(&flow));
        walks.relations.extend(walk_relations(&flow));
    }
    Ok(walks)
}
