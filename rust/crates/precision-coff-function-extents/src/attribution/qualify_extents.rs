use std::collections::BTreeMap;

use object::{LittleEndian, SectionIndex};
use precision_binary_model::InputIdentity;
use precision_coff::{CoffMaterial, CoffReadError};
use precision_decoder::Decoder;
use precision_pass_host::PassBudget;

use super::associations::read_associations;
use super::coff_function_extents::CoffFunctionExtents;
use super::partitioned::unwalked_section_classes;
use super::root_proof::RootProof;
use super::section_roots::analyze_section;
use crate::declaration::{
    CoffDeclarationSource, CoffFunctionDeclaration, read_codeview_declarations,
    read_function_declarations,
};
use crate::{
    CoffExtentError, CoffExtentWitness, CoffFunctionExtent, CoffObjectOrigin, CoffSectionClasses,
};

/// Qualifies every declared function root of one original COFF object.
///
/// Roots come from defined symbols of function type or with function auxiliaries.
/// Located `CodeView` procedures are roots too.
/// A root named by both is one root.
/// Each section is analysed on its own.
/// A sole top-level root is proved by the sole-root rule.
/// Several top-level roots are partitioned by their `CodeView` spans.
/// Every refused root keeps its cause.
///
/// Every witness names the `origin` of the object, which the caller knows from where it read the object.
///
/// # Errors
/// Object admission, traversal or body construction refusal of the whole material.
pub fn qualify_function_extents(
    material: &CoffMaterial<'_>,
    decoder: &dyn Decoder,
    origin: &CoffObjectOrigin,
    budget: &mut PassBudget<'_>,
) -> Result<CoffFunctionExtents, CoffExtentError> {
    admit_material(material)?;
    let symbols = read_function_declarations(material, budget)?;
    let codeview = read_codeview_declarations(material, budget)?;
    let declarations = merge_declarations(symbols, codeview.declarations, budget)?;
    let object = InputIdentity::of_content(material.bytes());
    let associations = read_associations(material, budget)?;
    let mut members_by_section: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (index, declaration) in declarations.iter().enumerate() {
        members_by_section
            .entry(declaration.section.0)
            .or_default()
            .push(index);
    }
    let mut verdicts = Vec::with_capacity(declarations.len());
    let mut sections = Vec::new();
    for (section, members) in &members_by_section {
        let associated = associations.get(section).map_or(&[][..], Vec::as_slice);
        let analysis = analyze_section(
            material,
            decoder,
            &declarations,
            members,
            associated,
            budget,
        )?;
        verdicts.extend(analysis.verdicts);
        if let Some(classes) = analysis.classes {
            sections.push(CoffSectionClasses {
                section: SectionIndex(*section),
                classes,
            });
        }
    }
    verdicts.sort_by_key(|(index, _)| *index);
    let extents = declarations
        .iter()
        .zip(verdicts)
        .map(|(declaration, (_, proof))| extent_of(object, origin, declaration, proof))
        .collect();
    let section_count = material.section_headers().map_or(0, <[_]>::len);
    for index in 1..=section_count {
        let section = SectionIndex(index);
        if sections
            .iter()
            .any(|classes: &CoffSectionClasses| classes.section == section)
        {
            continue;
        }
        let Some(view) = material.section(section, budget)? else {
            continue;
        };
        if view.header.characteristics.get(LittleEndian).0 & object::pe::IMAGE_SCN_MEM_EXECUTE.0
            == 0
        {
            continue;
        }
        if let Some(classes) =
            unwalked_section_classes(material, decoder, section, &declarations, budget)?
        {
            sections.push(CoffSectionClasses { section, classes });
        }
    }
    Ok(CoffFunctionExtents {
        extents,
        codeview_refusals: codeview.refusals,
        sections,
    })
}

/// Refuses a material that holds no object sections, or an object of another machine, before any declaration.
fn admit_material(material: &CoffMaterial<'_>) -> Result<(), CoffExtentError> {
    if material.import().is_some() {
        return Err(CoffExtentError::ImportMaterial);
    }
    let machine = material.machine();
    if machine != object::pe::IMAGE_FILE_MACHINE_I386 {
        return Err(CoffExtentError::Machine { machine });
    }
    Ok(())
}

/// The extent of one declared root with its witness and verdict.
fn extent_of(
    object: precision_binary_model::InputIdentity,
    origin: &CoffObjectOrigin,
    declaration: &CoffFunctionDeclaration,
    proof: RootProof,
) -> CoffFunctionExtent {
    CoffFunctionExtent {
        witness: CoffExtentWitness {
            object,
            origin: origin.clone(),
            section: declaration.section,
            relations: proof.relations,
        },
        entry: declaration.entry,
        source: declaration.source,
        declared_length: declaration.length,
        verdict: proof.verdict,
    }
}

/// One declared root per section entry, with every source that names it.
fn merge_declarations(
    symbols: Vec<CoffFunctionDeclaration>,
    codeview: Vec<CoffFunctionDeclaration>,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<CoffFunctionDeclaration>, CoffExtentError> {
    let mut merged: Vec<CoffFunctionDeclaration> = Vec::new();
    let mut position: BTreeMap<(usize, u32), usize> = BTreeMap::new();
    for declaration in symbols.into_iter().chain(codeview) {
        budget.checkpoint().map_err(CoffReadError::from)?;
        let key = (declaration.section.0, declaration.entry.get());
        if let Some(&index) = position.get(&key) {
            if let Some(existing) = merged.get_mut(index) {
                existing.symbol = existing.symbol.or(declaration.symbol);
                existing.length = existing.length.or(declaration.length);
                existing.source = combine(existing.source, declaration.source);
            }
        } else {
            position.insert(key, merged.len());
            merged.push(declaration);
        }
    }
    Ok(merged)
}

/// The source that names a root once both of its declarations are seen.
fn combine(first: CoffDeclarationSource, second: CoffDeclarationSource) -> CoffDeclarationSource {
    if first == second {
        first
    } else {
        CoffDeclarationSource::SymbolAndCodeView
    }
}
