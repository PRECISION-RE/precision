use std::collections::{BTreeMap, BTreeSet};

use object::{LittleEndian, SectionIndex};
use precision_coff::{CoffMaterial, CoffReadError, CoffSectionBacking, CoffSectionOffset};
use precision_decoder::Decoder;
use precision_pass_host::PassBudget;

use super::partitioned::partitioned_verdicts;
use super::root_proof::RootProof;
use super::section_geometry::SectionGeometry;
use super::sole_root::sole_root_verdict;
use super::spanned_root::SpannedRoot;
use crate::declaration::CoffFunctionDeclaration;
use crate::{CoffByteClassRange, CoffExtentCause, CoffExtentError, CoffExtentVerdict};

/// The verdicts of one section, with the class runs of its whole section when a walk classified it.
pub(super) struct SectionVerdicts {
    /// One verdict per declared root of the section.
    pub(super) verdicts: Vec<(usize, RootProof)>,
    /// The class runs covering the section once, when a sole or partitioned walk classified its bytes.
    pub(super) classes: Option<Vec<CoffByteClassRange>>,
}

/// Geometry of a backed section: its raw file offset and its byte length.
pub(super) fn section_geometry(
    material: &CoffMaterial<'_>,
    section: SectionIndex,
    budget: &mut PassBudget<'_>,
) -> Result<Option<SectionGeometry>, CoffExtentError> {
    let Some(view) = material.section(section, budget)? else {
        return Ok(None);
    };
    let CoffSectionBacking::Backed { bytes, .. } = view.backing else {
        return Ok(None);
    };
    Ok(Some(SectionGeometry {
        section,
        raw_start: u64::from(view.header.pointer_to_raw_data.get(LittleEndian)),
        size: u64::try_from(bytes.len()).unwrap_or(u64::MAX),
    }))
}

/// The exclusive end of a declared root's valid `CodeView` span, when it lies inside its section.
fn span_end(declaration: &CoffFunctionDeclaration, size: u64) -> Option<u64> {
    let length = declaration.length?;
    let end = u64::from(declaration.entry.get()).checked_add(length)?;
    (end <= size).then_some(end)
}

/// Whether the valid span of `owner` strictly contains the entry of `inner`.
fn span_contains(
    owner: &CoffFunctionDeclaration,
    owner_end: u64,
    inner: &CoffFunctionDeclaration,
) -> bool {
    let owner_entry = u64::from(owner.entry.get());
    let inner_entry = u64::from(inner.entry.get());
    owner_entry < inner_entry && inner_entry < owner_end
}

/// The exclusive span end of every member that has a valid span inside the section.
fn spans_of(
    members: &[usize],
    declarations: &[CoffFunctionDeclaration],
    size: u64,
) -> BTreeMap<usize, u64> {
    members
        .iter()
        .filter_map(|&index| {
            let declaration = declarations.get(index)?;
            span_end(declaration, size).map(|end| (index, end))
        })
        .collect()
}

/// The innermost owner of every member whose entry lies strictly inside another member's valid span.
fn owners_of(
    members: &[usize],
    declarations: &[CoffFunctionDeclaration],
    spans: &BTreeMap<usize, u64>,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeMap<usize, usize>, CoffExtentError> {
    let mut owners = BTreeMap::new();
    for &index in members {
        let Some(inner) = declarations.get(index) else {
            continue;
        };
        let mut owner: Option<(usize, u32)> = None;
        for &other in members {
            budget.checkpoint().map_err(CoffReadError::from)?;
            if other == index {
                continue;
            }
            let (Some(outer), Some(&end)) = (declarations.get(other), spans.get(&other)) else {
                continue;
            };
            if !span_contains(outer, end, inner) {
                continue;
            }
            let entry = outer.entry.get();
            if owner.is_none_or(|(_, current)| entry >= current) {
                owner = Some((other, entry));
            }
        }
        if let Some((owner, _)) = owner {
            owners.insert(index, owner);
        }
    }
    Ok(owners)
}

/// The verdicts of the roots nested in another root's span: each is a typed overlap that refuses no owner.
fn nested_verdicts(
    declarations: &[CoffFunctionDeclaration],
    owners: &BTreeMap<usize, usize>,
) -> Vec<(usize, RootProof)> {
    owners
        .iter()
        .map(|(&index, &owner)| {
            let owner_entry = declarations
                .get(owner)
                .map_or(0, |declaration| declaration.entry.get());
            (
                index,
                RootProof::without_walks(CoffExtentVerdict::unwalked(vec![
                    CoffExtentCause::NestedDeclaredRoot {
                        owner: CoffSectionOffset::new(owner_entry),
                    },
                ])),
            )
        })
        .collect()
}

/// The verdicts of a section whose geometry is unavailable: every root is refused for its unbacked section.
fn unbacked_verdicts(members: &[usize]) -> Vec<(usize, RootProof)> {
    members
        .iter()
        .map(|&index| {
            (
                index,
                RootProof::without_walks(CoffExtentVerdict::unwalked(vec![
                    CoffExtentCause::UnbackedSection,
                ])),
            )
        })
        .collect()
}

/// The declared roots of one section with their spans and their nested roots.
struct SectionRoots<'a> {
    /// Geometry of the section that holds the roots.
    geometry: &'a SectionGeometry,
    /// Every declaration of the section, by index.
    declarations: &'a [CoffFunctionDeclaration],
    /// Exclusive span end of each member with a valid span.
    spans: &'a BTreeMap<usize, u64>,
    /// Entries of the roots nested in each member's span.
    nested_of: &'a BTreeMap<usize, BTreeSet<CoffSectionOffset>>,
}

/// The verdicts of the top-level roots of a section: sole-root proof, partition, or refusal of every root.
fn top_level_verdicts(
    material: &CoffMaterial<'_>,
    decoder: &dyn Decoder,
    roots: &SectionRoots<'_>,
    top: &[usize],
    associated: &[SectionIndex],
    budget: &mut PassBudget<'_>,
) -> Result<SectionVerdicts, CoffExtentError> {
    let (declarations, spans, nested_of) = (roots.declarations, roots.spans, roots.nested_of);
    if let [only] = top {
        let Some(declaration) = declarations.get(*only) else {
            return Ok(SectionVerdicts {
                verdicts: Vec::new(),
                classes: None,
            });
        };
        let nested = nested_of.get(only).cloned().unwrap_or_default();
        let proof = sole_root_verdict(material, decoder, declaration, associated, &nested, budget)?;
        let classes = proof_classes(&proof);
        return Ok(SectionVerdicts {
            verdicts: vec![(*only, proof)],
            classes: (!classes.is_empty()).then_some(classes),
        });
    }
    let spanned: Vec<SpannedRoot> = top
        .iter()
        .filter_map(|&index| {
            let declaration = *declarations.get(index)?;
            let end = *spans.get(&index)?;
            let nested = nested_of.get(&index).cloned().unwrap_or_default();
            Some(SpannedRoot {
                declaration,
                end,
                nested,
            })
        })
        .collect();
    if spanned.len() == top.len() {
        let partition = partitioned_verdicts(
            material,
            decoder,
            roots.geometry,
            &spanned,
            associated,
            budget,
        )?;
        let verdicts = top.iter().copied().zip(partition.proofs).collect();
        return Ok(SectionVerdicts {
            verdicts,
            classes: Some(partition.classes),
        });
    }
    let verdicts = top
        .iter()
        .map(|&index| {
            (
                index,
                RootProof::without_walks(CoffExtentVerdict::unwalked(vec![
                    CoffExtentCause::NotSoleRoot { roots: top.len() },
                ])),
            )
        })
        .collect();
    Ok(SectionVerdicts {
        verdicts,
        classes: None,
    })
}

/// The class runs of a sole root's verdict, which classifies its whole section.
fn proof_classes(proof: &RootProof) -> Vec<CoffByteClassRange> {
    match &proof.verdict {
        CoffExtentVerdict::Qualified { classes, .. }
        | CoffExtentVerdict::Unqualified { classes, .. } => classes.clone(),
    }
}

/// Verdicts of every declared root of one section, each keyed by its index in the declaration list.
///
/// A section with one top-level root is proved by the sole-root rule.
/// Roots nested in another root's valid span are typed overlaps that refuse nothing else.
/// A section with several top-level roots is partitioned by their valid spans when every one has a span.
/// Every top-level root is refused with its cause otherwise.
pub(super) fn analyze_section(
    material: &CoffMaterial<'_>,
    decoder: &dyn Decoder,
    declarations: &[CoffFunctionDeclaration],
    members: &[usize],
    associated: &[SectionIndex],
    budget: &mut PassBudget<'_>,
) -> Result<SectionVerdicts, CoffExtentError> {
    let Some(&first) = members.first() else {
        return Ok(SectionVerdicts {
            verdicts: Vec::new(),
            classes: None,
        });
    };
    let Some(&section) = declarations
        .get(first)
        .map(|declaration| &declaration.section)
    else {
        return Ok(SectionVerdicts {
            verdicts: Vec::new(),
            classes: None,
        });
    };
    let Some(geometry) = section_geometry(material, section, budget)? else {
        return Ok(SectionVerdicts {
            verdicts: unbacked_verdicts(members),
            classes: None,
        });
    };
    let spans = spans_of(members, declarations, geometry.size);
    let owners = owners_of(members, declarations, &spans, budget)?;
    let mut nested_of: BTreeMap<usize, BTreeSet<CoffSectionOffset>> = BTreeMap::new();
    for (&inner, &owner) in &owners {
        if let Some(declaration) = declarations.get(inner) {
            nested_of
                .entry(owner)
                .or_default()
                .insert(declaration.entry);
        }
    }
    let top: Vec<usize> = members
        .iter()
        .copied()
        .filter(|index| !owners.contains_key(index))
        .collect();
    let mut verdicts = nested_verdicts(declarations, &owners);
    let roots = SectionRoots {
        geometry: &geometry,
        declarations,
        spans: &spans,
        nested_of: &nested_of,
    };
    let top_level = top_level_verdicts(material, decoder, &roots, &top, associated, budget)?;
    verdicts.extend(top_level.verdicts);
    Ok(SectionVerdicts {
        verdicts,
        classes: top_level.classes,
    })
}
