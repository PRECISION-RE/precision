use super::super::seeds::Seeds;
use super::{instruction_coverage, metadata_coverage::MetadataCoverage};
use bon::Builder;
use precision_binary_model::VirtualAddress;
use precision_decoder::DecodedInstruction;
use precision_loader::LoadedImage;
use std::collections::BTreeMap;

/// Executable metadata-derived roots preserving independently supported overlaps.
#[derive(Debug, Clone, Copy, Builder)]
pub(in crate::recovery) struct EntryAdmission<'a> {
    image: &'a LoadedImage,
    bytes: &'a [u8],
    instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
    seeds: &'a Seeds,
    metadata: &'a MetadataCoverage,
}

impl EntryAdmission<'_> {
    pub(in crate::recovery) fn permits(&self, target: VirtualAddress) -> bool {
        self.image.executable_bytes_at(self.bytes, target).is_some()
            && (self.seeds.contains_key(&target)
                || (!self.metadata.contains(target)
                    && !instruction_coverage::contains_interior(self.instructions, target)))
    }
}
