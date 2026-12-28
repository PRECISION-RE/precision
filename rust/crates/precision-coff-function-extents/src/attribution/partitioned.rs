use std::collections::BTreeSet;

use precision_binary_model::{FileOffset, StageAddress, StageRange, VirtualAddress};
use precision_claims::FunctionBody;
use precision_coff::{CoffMaterial, CoffReadError, CoffSectionBacking, CoffSectionOffset};
use precision_decoder::Decoder;
use precision_pass_host::PassBudget;

use super::exit_evidence::exit_evidence;
use super::incoming_references::{incoming_references, unreached_reference_targets};
use super::mutable_tables::mutable_table_causes;
use super::owner_walk::{OwnerSpan, walk_owner};
use super::root_proof::RootProof;
use super::section_geometry::SectionGeometry;
use super::spanned_root::SpannedRoot;
use super::walk_causes::{WalkCauses, walk_causes};
use crate::classification::byte_classes::{
    WalkRanges, claimed_offsets, paint, paint_data_references, runs, table_evidence, walk_ranges,
};
use crate::constants::ZERO_BYTE;
use crate::declaration::CoffFunctionDeclaration;
use crate::exception_entries::secondary_entries::walk_exception_entries;
use crate::witness::walk_relations::walk_relations;
use crate::{
    CoffByteClass, CoffByteClassRange, CoffExitEvidence, CoffExtentCause, CoffExtentError,
    CoffExtentVerdict, CoffReferenceEvidence, CoffTableEvidence, CoffWitnessRelation,
};

/// The walk of one spanned root, with its own exception entries.
struct RootWalk {
    /// Every reached instruction start, the entry included.
    reached: BTreeSet<CoffSectionOffset>,
    /// Every reached instruction with its byte length, for the body.
    ranges: Vec<(CoffSectionOffset, u64)>,
    /// Conflicts and coverage limits of the walk and of its exception entries.
    causes: WalkCauses,
    /// Relations of the walk and of its exception entries that the witness lists.
    relations: Vec<CoffWitnessRelation>,
    /// Byte ranges of the walk, for the classes of the root's span.
    walk_ranges: WalkRanges,
    /// Exception entry ranges of the root, which the classes of its span name.
    exception_ranges: Vec<(CoffSectionOffset, u64)>,
    /// Dispatch tables that the walk resolved in the section.
    tables: Vec<CoffTableEvidence>,
    /// Places where the walk leaves the section.
    exits: Vec<CoffExitEvidence>,
}

/// The verdicts of the spanned roots of one section, with the classes of the whole section.
pub(super) struct PartitionedVerdicts {
    /// One proof per spanned root, in the order of `roots`.
    pub(super) proofs: Vec<RootProof>,
    /// The class runs of the whole section, which cover every byte of it once.
    pub(super) classes: Vec<CoffByteClassRange>,
}

/// Verdicts of the spanned roots of one section, each in the order of `roots`.
///
/// Each root walks its own code with stops at the other roots' entries outside its span.
/// A root is qualified only when its walks have no conflict and no lower bound.
/// A root is refused while any address reference into the section is unreached.
/// A root is refused while any byte of the section is unclaimed.
/// Its body is the code its walk reached, with its own declared unreached bytes.
/// Its classes are the runs of its own span only.
pub(super) fn partitioned_verdicts(
    material: &CoffMaterial<'_>,
    decoder: &dyn Decoder,
    geometry: &SectionGeometry,
    roots: &[SpannedRoot],
    associated: &[object::SectionIndex],
    budget: &mut PassBudget<'_>,
) -> Result<PartitionedVerdicts, CoffExtentError> {
    let mut walks = Vec::with_capacity(roots.len());
    for root in roots {
        walks.push(walk_root(
            material, decoder, geometry, roots, root, associated, budget,
        )?);
    }
    let mut reached: BTreeSet<CoffSectionOffset> =
        roots.iter().map(|root| root.declaration.entry).collect();
    for walk in &walks {
        reached.extend(walk.reached.iter().copied());
    }
    let Some(first) = roots.first() else {
        return Ok(PartitionedVerdicts {
            proofs: Vec::new(),
            classes: Vec::new(),
        });
    };
    let incoming = incoming_references(material, &first.declaration, &reached, budget)?;
    let references = incoming.causes;
    let reference_evidence = incoming.evidence;
    let contents = match material.section(geometry.section, budget)? {
        Some(section) => match section.backing {
            CoffSectionBacking::Backed { bytes, .. } => bytes,
            CoffSectionBacking::Unbacked { .. } => &[],
        },
        None => &[],
    };
    let classes = section_classes(
        roots,
        &walks,
        contents,
        &unreached_reference_targets(&reference_evidence),
        decoder,
    );
    let unclaimed = classes
        .iter()
        .find(|run| run.class == CoffByteClass::Unclaimed)
        .map(|run| CoffExtentCause::UnclaimedSectionBytes { offset: run.start });
    charge_copies::<CoffByteClassRange>(classes.len(), budget)?;
    let mut proofs = Vec::with_capacity(roots.len());
    for (root, walk) in roots.iter().zip(walks) {
        budget.checkpoint().map_err(CoffReadError::from)?;
        charge_copies::<CoffExtentCause>(references.len(), budget)?;
        charge_copies::<CoffReferenceEvidence>(reference_evidence.len(), budget)?;
        let span = span_runs(&classes, root, budget)?;
        proofs.push(verdict_of(
            geometry,
            root,
            walk,
            span,
            &references,
            &reference_evidence,
            unclaimed.as_ref(),
        )?);
    }
    Ok(PartitionedVerdicts { proofs, classes })
}

/// Charges `count` retained copies of one record type to the budget.
fn charge_copies<T>(count: usize, budget: &mut PassBudget<'_>) -> Result<(), CoffExtentError> {
    for _ in 0..count {
        budget.charge_storage::<T>(0).map_err(CoffReadError::from)?;
    }
    Ok(())
}

/// The runs of the section classes inside the span of `root`, each charged to the budget.
fn span_runs(
    classes: &[CoffByteClassRange],
    root: &SpannedRoot,
    budget: &mut PassBudget<'_>,
) -> Result<Vec<CoffByteClassRange>, CoffExtentError> {
    let start = u64::from(root.declaration.entry.get());
    let mut runs = Vec::new();
    for run in classes {
        let run_start = u64::from(run.start.get());
        let lo = run_start.max(start);
        let hi = (run_start + run.length).min(root.end);
        if lo < hi {
            budget
                .charge_storage::<CoffByteClassRange>(0)
                .map_err(CoffReadError::from)?;
            runs.push(CoffByteClassRange {
                start: CoffSectionOffset::new(u32::try_from(lo).unwrap_or(u32::MAX)),
                length: hi - lo,
                class: run.class,
            });
        }
    }
    Ok(runs)
}

/// Walks one root with the stops of the other roots that lie outside its span.
fn walk_root(
    material: &CoffMaterial<'_>,
    decoder: &dyn Decoder,
    geometry: &SectionGeometry,
    roots: &[SpannedRoot],
    root: &SpannedRoot,
    associated: &[object::SectionIndex],
    budget: &mut PassBudget<'_>,
) -> Result<RootWalk, CoffExtentError> {
    let own_entry = u64::from(root.declaration.entry.get());
    let stops: BTreeSet<CoffSectionOffset> = roots
        .iter()
        .map(|other| other.declaration.entry)
        .filter(|entry| {
            let offset = u64::from(entry.get());
            !(own_entry <= offset && offset < root.end)
        })
        .collect();
    let declared: BTreeSet<CoffSectionOffset> =
        roots.iter().map(|root| root.declaration.entry).collect();
    let flow = walk_owner(
        material,
        decoder,
        &OwnerSpan {
            section: geometry.section,
            entry: root.declaration.entry,
            start: own_entry,
            end: root.end,
            stops: &stops,
            declared: &declared,
            nested: &root.nested,
        },
        budget,
    )?;
    let exceptions = walk_exception_entries(
        material,
        decoder,
        &root.declaration,
        associated,
        &stops,
        budget,
    )?;
    let mut causes = walk_causes(&flow);
    causes.absorb(exceptions.causes);
    causes
        .lower_bound
        .extend(mutable_table_causes(material, &flow, budget)?);
    let mut reached: BTreeSet<CoffSectionOffset> = flow.instructions.keys().copied().collect();
    reached.extend(exceptions.reached.iter().copied());
    reached.extend(claimed_offsets(&flow, geometry.section));
    let mut ranges: Vec<(CoffSectionOffset, u64)> = flow
        .instructions
        .iter()
        .map(|(offset, instruction)| {
            (
                *offset,
                u64::try_from(instruction.bytes.len()).unwrap_or(u64::MAX),
            )
        })
        .collect();
    let tables = table_evidence(&flow);
    let exception_ranges = exceptions.ranges.clone();
    ranges.extend(exceptions.ranges);
    let mut relations = walk_relations(&flow);
    relations.extend(exceptions.relations);
    relations.extend(
        root.nested
            .iter()
            .map(|&entry| CoffWitnessRelation::NestedEntry { entry }),
    );
    let exits = exit_evidence(&flow);
    Ok(RootWalk {
        reached,
        ranges,
        causes,
        relations,
        walk_ranges: walk_ranges(&flow, geometry.section),
        exception_ranges,
        tables,
        exits,
    })
}

/// The class runs of an executable section that no walk classified.
///
/// Each declared span with a valid length is declared unreached; every other byte is padding or unclaimed.
pub(super) fn unwalked_section_classes(
    material: &CoffMaterial<'_>,
    decoder: &dyn Decoder,
    section: object::SectionIndex,
    declarations: &[CoffFunctionDeclaration],
    budget: &mut PassBudget<'_>,
) -> Result<Option<Vec<CoffByteClassRange>>, CoffExtentError> {
    let Some(view) = material.section(section, budget)? else {
        return Ok(None);
    };
    let CoffSectionBacking::Backed {
        bytes: contents, ..
    } = view.backing
    else {
        return Ok(None);
    };
    let size = u64::try_from(contents.len()).unwrap_or(u64::MAX);
    let spanned: Vec<SpannedRoot> = declarations
        .iter()
        .filter(|declaration| declaration.section == section)
        .filter_map(|declaration| {
            let length = declaration.length?;
            let end = u64::from(declaration.entry.get()).checked_add(length)?;
            (end <= size).then(|| SpannedRoot {
                declaration: *declaration,
                end,
                nested: BTreeSet::new(),
            })
        })
        .collect();
    let classes = section_classes(&spanned, &[], contents, &[], decoder);
    charge_copies::<CoffByteClassRange>(classes.len(), budget)?;
    Ok(Some(classes))
}

/// The length of the padding at `offset`: a zero byte, or a `nop` or `int3` that the decoder reads there.
fn padding_length(contents: &[u8], decoder: &dyn Decoder, offset: u64) -> Option<u64> {
    let index = usize::try_from(offset).ok()?;
    let rest = contents.get(index..)?;
    if rest.first() == Some(&ZERO_BYTE) {
        return Some(1);
    }
    let instruction = decoder.decode(rest, VirtualAddress::new(offset)).ok()?;
    matches!(instruction.mnemonic().as_str(), "nop" | "int3")
        .then(|| u64::from(instruction.length().get()))
}

/// The class of every byte of the section, as runs that cover it exactly once, in order.
///
/// Walks claim their instructions, exception entries, dispatch tables and byte maps.
/// Each class outranks the one before it.
/// An address reference that no walk reaches names a data reference.
/// Inside a declared span every other byte is declared unreached, filler included.
/// Outside every span a byte is padding when the decoder proves it, and unclaimed otherwise.
fn section_classes(
    roots: &[SpannedRoot],
    walks: &[RootWalk],
    contents: &[u8],
    unreached_targets: &[u64],
    decoder: &dyn Decoder,
) -> Vec<CoffByteClassRange> {
    let size = contents.len();
    let mut classes: Vec<Option<CoffByteClass>> = vec![None; size];
    for walk in walks {
        paint(
            &mut classes,
            0,
            walk.walk_ranges.instructions(),
            CoffByteClass::Instruction,
        );
    }
    for walk in walks {
        let exceptions: Vec<(u64, u64)> = walk
            .exception_ranges
            .iter()
            .map(|(offset, length)| (u64::from(offset.get()), *length))
            .collect();
        paint(&mut classes, 0, &exceptions, CoffByteClass::ExceptionEntry);
    }
    for walk in walks {
        paint(
            &mut classes,
            0,
            walk.walk_ranges.tables(),
            CoffByteClass::Table,
        );
    }
    for walk in walks {
        paint(
            &mut classes,
            0,
            walk.walk_ranges.byte_tables(),
            CoffByteClass::ByteTable,
        );
    }
    paint_data_references(&mut classes, 0, unreached_targets);
    let mut spanned = vec![false; size];
    for root in roots {
        let start = usize::try_from(u64::from(root.declaration.entry.get())).unwrap_or(usize::MAX);
        let end = usize::try_from(root.end).unwrap_or(usize::MAX).min(size);
        for flag in spanned.iter_mut().take(end).skip(start) {
            *flag = true;
        }
    }
    let mut index = 0;
    while index < size {
        if classes.get(index).is_some_and(Option::is_some) {
            index += 1;
        } else if is_spanned(&spanned, index) {
            set_class(&mut classes, index, CoffByteClass::DeclaredUnreached);
            index += 1;
        } else if let Some(length) = free_padding(contents, decoder, index, &classes, &spanned) {
            for slot in classes.iter_mut().skip(index).take(length) {
                *slot = Some(CoffByteClass::Padding);
            }
            index += length;
        } else {
            set_class(&mut classes, index, CoffByteClass::Unclaimed);
            index += 1;
        }
    }
    let resolved: Vec<CoffByteClass> = classes
        .iter()
        .map(|slot| slot.unwrap_or(CoffByteClass::Unclaimed))
        .collect();
    runs(&resolved, 0)
}

/// The length of the padding at `offset` when every byte of it is free: outside every span and not yet classed.
fn free_padding(
    contents: &[u8],
    decoder: &dyn Decoder,
    offset: usize,
    classes: &[Option<CoffByteClass>],
    spanned: &[bool],
) -> Option<usize> {
    let length = usize::try_from(padding_length(
        contents,
        decoder,
        u64::try_from(offset).ok()?,
    )?)
    .ok()?;
    let end = offset.checked_add(length)?;
    let free = end <= classes.len()
        && (offset..end).all(|index| {
            classes.get(index).is_some_and(Option::is_none) && !is_spanned(spanned, index)
        });
    free.then_some(length)
}

/// Whether the byte at `index` lies inside a declared span; a missing flag is treated as spanned, never free.
fn is_spanned(spanned: &[bool], index: usize) -> bool {
    spanned.get(index).copied().unwrap_or(true)
}

/// Gives the byte at `index` its class, when the section holds that byte.
fn set_class(classes: &mut [Option<CoffByteClass>], index: usize, class: CoffByteClass) {
    if let Some(slot) = classes.get_mut(index) {
        *slot = Some(class);
    }
}

/// The verdict of one spanned root from its walk, its classes, the section's references and its coverage.
fn verdict_of(
    geometry: &SectionGeometry,
    root: &SpannedRoot,
    walk: RootWalk,
    classes: Vec<CoffByteClassRange>,
    references: &[CoffExtentCause],
    reference_evidence: &[CoffReferenceEvidence],
    unclaimed: Option<&CoffExtentCause>,
) -> Result<RootProof, CoffExtentError> {
    let entry = root.declaration.entry;
    let relations = walk.relations;
    let mut blocking = walk.causes.conflicts;
    blocking.extend(references.iter().cloned());
    blocking.extend(unclaimed.cloned());
    let mut lower_bound = walk.causes.lower_bound;
    if walk.ranges.is_empty() {
        blocking.push(CoffExtentCause::NoReachedCode { entry });
    }
    // A partitioned root has no sole-root proof, so its coverage must be complete: any lower bound refuses it.
    if !blocking.is_empty() || !lower_bound.is_empty() {
        blocking.append(&mut lower_bound);
        return Ok(RootProof {
            verdict: CoffExtentVerdict::Unqualified {
                causes: blocking,
                classes,
                tables: walk.tables,
                references: reference_evidence.to_vec(),
                exits: walk.exits,
            },
            relations,
        });
    }
    let mut ranges = Vec::with_capacity(walk.ranges.len());
    for (offset, length) in walk.ranges {
        let start = geometry.raw_start + u64::from(offset.get());
        ranges.push(StageRange::new(
            StageAddress::FileImage(FileOffset::new(start)),
            length,
        )?);
    }
    for (offset, length) in walk
        .walk_ranges
        .resolved_tables()
        .filter(|(_, length)| *length > 0)
    {
        let start = geometry.raw_start + offset;
        ranges.push(StageRange::new(
            StageAddress::FileImage(FileOffset::new(start)),
            length,
        )?);
    }
    // The declared unreached bytes of the other roots' spans belong to those roots' bodies, never to this one.
    let own_start = u64::from(entry.get());
    for run in classes
        .iter()
        .filter(|run| run.class == CoffByteClass::DeclaredUnreached)
    {
        let run_start = u64::from(run.start.get());
        let start = run_start.max(own_start);
        let end = (run_start + run.length).min(root.end);
        if start < end {
            ranges.push(StageRange::new(
                StageAddress::FileImage(FileOffset::new(geometry.raw_start + start)),
                end - start,
            )?);
        }
    }
    let body = FunctionBody::new(ranges)?;
    Ok(RootProof {
        verdict: CoffExtentVerdict::Qualified {
            body,
            lower_bound: Vec::new(),
            classes,
            tables: walk.tables,
            references: reference_evidence.to_vec(),
            exits: walk.exits,
        },
        relations,
    })
}
