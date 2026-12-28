use super::super::{flow_facts::FlowFacts, seeds::Seeds};
use crate::JumpTable;
use precision_binary_model::VirtualAddress;
use precision_decoder::DecodedInstruction;
use std::collections::BTreeMap;

/// Borrowed instruction, root and flow evidence shared by graph construction.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub(in crate::recovery) struct GraphInputs<'a> {
    pub(in crate::recovery) instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
    pub(in crate::recovery) seeds: &'a Seeds,
    pub(in crate::recovery) tables: &'a BTreeMap<VirtualAddress, JumpTable>,
    #[builder(default)]
    pub(in crate::recovery) flow_facts: FlowFacts<'a>,
}
