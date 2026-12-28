use std::collections::{BTreeMap, BTreeSet};

use bon::Builder;
use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodedInstruction, Decoder};
use precision_loader::LoadedImage;

use super::super::{flow_facts::FlowFacts, seeds::Seeds};
use super::routines::{EntryBoundary, Filler, RoutineCheck, SwitchData};

/// What the recovery knows when it looks for further entries.
#[derive(Debug, Clone, Copy, Builder)]
pub(in crate::recovery) struct RecoveredCode<'a> {
    pub(in crate::recovery) image: &'a LoadedImage,
    pub(in crate::recovery) bytes: &'a [u8],
    pub(in crate::recovery) decoder: &'a dyn Decoder,
    pub(in crate::recovery) instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
    pub(in crate::recovery) seeds: &'a Seeds,
    pub(in crate::recovery) switch_data: &'a SwitchData,
    pub(in crate::recovery) import_slots: &'a BTreeSet<VirtualAddress>,
    pub(in crate::recovery) flow_facts: FlowFacts<'a>,
}

impl<'a> RecoveredCode<'a> {
    pub(in crate::recovery) fn boundary(&self) -> EntryBoundary<'a> {
        EntryBoundary::builder()
            .image(self.image)
            .bytes(self.bytes)
            .decoder(self.decoder)
            .instructions(self.instructions)
            .flow_facts(self.flow_facts)
            .switch_data(self.switch_data)
            .import_slots(self.import_slots)
            .build()
    }

    pub(in crate::recovery) const fn filler(&self) -> Filler<'a> {
        Filler::new(self.image, self.bytes, self.decoder)
    }

    pub(in crate::recovery) fn routine(&self) -> RoutineCheck<'a> {
        RoutineCheck::builder()
            .image(self.image)
            .bytes(self.bytes)
            .decoder(self.decoder)
            .instructions(self.instructions)
            .seeds(self.seeds)
            .switch_data(self.switch_data)
            .import_slots(self.import_slots)
            .build()
    }
}
