use crate::{TransferDestination, TransferResolution};
use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, DecodedInstruction, PointerWidth};
use precision_loader::LoadedImage;
use precision_pass_host::PassBudget;
use precision_pass_host::PassStop;
use std::collections::{BTreeMap, BTreeSet};

/// Resolves encoded transfers against decoded instructions and declared imports.
pub(super) struct TransferResolver<'a> {
    instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
    import_slots: BTreeSet<VirtualAddress>,
}

#[bon::bon]
impl<'a> TransferResolver<'a> {
    /// Import-slot admission within the active pass budget.
    #[builder]
    pub(super) fn new(
        instructions: &'a BTreeMap<VirtualAddress, DecodedInstruction>,
        image: &LoadedImage,
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, PassStop> {
        let import_slots = super::discovery::declared_imports::collect(image, budget)?;
        Ok(Self {
            instructions,
            import_slots,
        })
    }

    /// Only call and unconditional near-jump edges carry a resolution.
    pub(super) fn resolve(
        &self,
        source: VirtualAddress,
        budget: &mut PassBudget<'_>,
    ) -> Result<Option<TransferResolution>, PassStop> {
        let Some(flow) = self
            .instructions
            .get(&source)
            .and_then(DecodedInstruction::control_flow)
        else {
            return Ok(None);
        };
        let start = match flow {
            ControlFlow::DirectCall(target) => target,
            ControlFlow::DirectJump(_) | ControlFlow::IndirectJump(_) => source,
            ControlFlow::IndirectCall(slot) => {
                budget.charge::<TransferResolution>(0)?;
                return Ok(Some(
                    TransferResolution::builder()
                        .path(Vec::new())
                        .destination(self.indirect(source, slot))
                        .build(),
                ));
            }
            _ => return Ok(None),
        };
        let mut address = start;
        let mut visited = BTreeSet::new();
        let mut path = Vec::new();
        let destination = loop {
            budget.checkpoint()?;
            if visited.contains(&address) {
                break TransferDestination::Cycle(address);
            }
            let Some(instruction) = self.instructions.get(&address) else {
                break TransferDestination::Undecoded(address);
            };
            match instruction.control_flow() {
                Some(ControlFlow::DirectJump(target)) => {
                    budget.charge::<VirtualAddress>(size_of::<VirtualAddress>())?;
                    visited.insert(address);
                    path.push(address);
                    address = target;
                }
                Some(ControlFlow::IndirectJump(slot)) => {
                    budget.charge::<VirtualAddress>(0)?;
                    path.push(address);
                    break self.indirect(address, slot);
                }
                Some(_) => break TransferDestination::Code(address),
                None => break TransferDestination::UnknownSemantics(address),
            }
        };
        budget.charge::<TransferResolution>(0)?;
        Ok(Some(
            TransferResolution::builder()
                .path(path)
                .destination(destination)
                .build(),
        ))
    }

    fn indirect(
        &self,
        source: VirtualAddress,
        slot: Option<VirtualAddress>,
    ) -> TransferDestination {
        match slot {
            Some(slot)
                if self.import_slots.contains(&slot)
                    && self
                        .instructions
                        .get(&source)
                        .and_then(DecodedInstruction::indirect_pointer_width)
                        == Some(PointerWidth::Bits32) =>
            {
                TransferDestination::ImportSlot(slot)
            }
            _ => TransferDestination::Indirect(source),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "synthetic decoded instructions")]
    use super::*;
    use precision_decoder::Decoder;
    use precision_decoder_iced_x86::IcedDecoder;
    use precision_loader::Loader;
    use precision_loader_object::ObjectLoader;
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn traversal_itself_obeys_entry_memory_and_deadline_bounds() {
        let image = ObjectLoader
            .load(
                &precision_fixtures::small_image(),
                &ResourceBounds::default(),
            )
            .unwrap();
        let start = VirtualAddress::new(0x0040_1000);
        let second = VirtualAddress::new(0x0040_1002);
        let instructions = BTreeMap::from([
            (start, IcedDecoder.decode(&[0xeb, 0], start).unwrap()),
            (second, IcedDecoder.decode(&[0xeb, 0xfc], second).unwrap()),
        ]);
        for bounds in [
            ResourceBounds::builder().entry_count(1).build(),
            ResourceBounds::builder().pass_memory_bytes(0).build(),
        ] {
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            let mut budget = PassBudget::new(&context);
            let resolver = TransferResolver::builder()
                .instructions(&instructions)
                .image(&image)
                .budget(&mut budget)
                .build()
                .unwrap();
            assert!(matches!(
                resolver.resolve(start, &mut budget),
                Err(PassStop::Bound(_))
            ));
        }
        let bounds = ResourceBounds::builder().pass_time_budget_ms(0).build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let mut budget = PassBudget::new(&context);
        let resolver = TransferResolver::builder()
            .instructions(&instructions)
            .image(&image)
            .budget(&mut budget)
            .build()
            .unwrap();
        assert!(matches!(
            resolver.resolve(start, &mut budget),
            Err(PassStop::DeadlineReached)
        ));
    }
}
