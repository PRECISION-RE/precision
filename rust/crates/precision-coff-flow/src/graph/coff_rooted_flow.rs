use std::collections::{BTreeMap, BTreeSet};

use precision_coff::{CoffMaterial, CoffRelocationRecord, CoffSection, CoffSectionOffset};
use precision_decoder::Decoder;

use super::{
    CoffCrossRootEntry, CoffFlowEdge, CoffFlowExit, CoffFlowInstruction, CoffRootedByteMap,
    CoffRootedTable,
};
use crate::CoffFlowIssue;

/// Entry-specific reachability hypothesis, without semantic function ownership certification.
#[derive(Debug, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct CoffRootedFlow<'source, 'data, 'decoder> {
    /// Actual source material retaining original backing and positional records.
    pub material: &'source CoffMaterial<'data>,
    /// Actual decoder instance; its own reproducibility determines attestation.
    pub decoder: &'decoder dyn Decoder,
    /// Complete original executable section.
    pub section: CoffSection<'data>,
    /// Distinguished original entry coordinate.
    pub entry: CoffSectionOffset,
    /// Admitted original instructions, ordered by source coordinate.
    pub instructions: BTreeMap<CoffSectionOffset, CoffFlowInstruction<'data>>,
    /// Every attempted rooted destination, including refused ones.
    pub attempted: BTreeSet<CoffSectionOffset>,
    /// Complete direct branch, call and continuation relations.
    pub edges: Vec<CoffFlowEdge>,
    /// Destinations refused before an instruction could be admitted.
    pub refused: BTreeMap<CoffSectionOffset, CoffFlowIssue>,
    /// Complete original relocation inventory, including unreachable contributions.
    pub source_relocations: Vec<CoffRelocationRecord<'data>>,
    /// Caller-supplied opaque stop offsets, where another root's walk takes over.
    pub stops: BTreeSet<CoffSectionOffset>,
    /// Branch and fallthrough transfers that reached a stop offset, each with its kind.
    pub cross_root_entries: Vec<CoffCrossRootEntry>,
    /// Transfers that leave the rooted walk, each with its relocation ordinal when it has one.
    pub exits: Vec<CoffFlowExit>,
    /// Dispatch tables that reached walked dispatch jumps, each with its conflicts.
    pub tables: Vec<CoffRootedTable>,
    /// Byte-index tables read by walked byte-index loads, each with its bound and conflicts.
    pub byte_maps: Vec<CoffRootedByteMap>,
}
