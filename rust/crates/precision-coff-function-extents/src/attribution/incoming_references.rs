use object::SectionIndex;
use precision_coff::{CoffMaterial, CoffRelocationTarget, CoffRelocationTargetError};
use std::collections::BTreeSet;

use precision_coff::CoffSectionOffset;
use precision_pass_host::PassBudget;

use crate::classification::is_address_reference;
use crate::constants::DEBUG_SECTION_PREFIX;
use crate::declaration::CoffFunctionDeclaration;
use crate::{CoffExtentCause, CoffExtentError, CoffReferenceEvidence};

/// The section offsets that the address references name when no walk reaches them.
pub(crate) fn unreached_reference_targets(evidence: &[CoffReferenceEvidence]) -> Vec<u64> {
    evidence
        .iter()
        .filter(|evidence| !evidence.reached)
        .map(|evidence| u64::from(evidence.target.get()))
        .collect()
}

/// The address references into the declaring section: the causes of those that no walk reaches.
///
/// Each reference also keeps its evidence, with whether a walk reaches it.
pub(crate) struct IncomingReferences {
    /// Causes of the references whose target no walk reaches.
    pub(crate) causes: Vec<CoffExtentCause>,
    /// Every reference into the declaring section, in section and relocation order.
    pub(crate) evidence: Vec<CoffReferenceEvidence>,
}

/// Every incoming address reference into the declaring section, with the references that the walk does not cover.
///
/// Debug sections never hold a function's code addresses, so their fields from other sections are excluded.
pub(crate) fn incoming_references(
    material: &CoffMaterial<'_>,
    declaration: &CoffFunctionDeclaration,
    reached: &BTreeSet<CoffSectionOffset>,
    budget: &mut PassBudget<'_>,
) -> Result<IncomingReferences, CoffExtentError> {
    let mut causes = Vec::new();
    let mut evidence = Vec::new();
    let section_count = material.section_headers().map_or(0, <[_]>::len);
    for index in 1..=section_count {
        let source_index = SectionIndex(index);
        let Some(source) = material.section(source_index, budget)? else {
            continue;
        };
        if source_index != declaration.section && source.name.starts_with(DEBUG_SECTION_PREFIX) {
            continue;
        }
        for record in material.section_relocations(source_index, budget)? {
            if !is_address_reference(&record) {
                continue;
            }
            match material.relocation_target(&record, budget) {
                Ok(CoffRelocationTarget::SectionOffset { section, offset })
                    if section == declaration.section =>
                {
                    let is_reached = offset == declaration.entry || reached.contains(&offset);
                    evidence.push(CoffReferenceEvidence {
                        source: source_index,
                        ordinal: record.ordinal,
                        target: offset,
                        reached: is_reached,
                    });
                    if !is_reached {
                        causes.push(CoffExtentCause::UnreachedReference {
                            source: source_index,
                            ordinal: record.ordinal,
                            target: offset,
                        });
                    }
                }
                Err(CoffRelocationTargetError::NonzeroSectionAddress { .. }) => {
                    causes.push(CoffExtentCause::UnevaluatedReference {
                        source: source_index,
                        ordinal: record.ordinal,
                    });
                }
                Err(CoffRelocationTargetError::Read(source_error)) => {
                    return Err(CoffExtentError::Source(source_error));
                }
                Ok(_) | Err(_) => {}
            }
        }
    }
    Ok(IncomingReferences { causes, evidence })
}
