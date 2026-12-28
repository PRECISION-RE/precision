use bon::Builder;
use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, Decoder, TypedInstruction};
use precision_pass_host::{PassBudget, PassStop};

/// Checked typed instruction cursor over one mapped executable span.
#[derive(Debug, Builder)]
pub(super) struct RegistrationCursor<'a> {
    bytes: &'a [u8],
    address: VirtualAddress,
    decoder: &'a dyn Decoder,
}

impl RegistrationCursor<'_> {
    pub(super) const fn address(&self) -> VirtualAddress {
        self.address
    }

    pub(super) fn next(
        &mut self,
        budget: &PassBudget<'_>,
    ) -> Result<Option<(VirtualAddress, TypedInstruction)>, PassStop> {
        budget.checkpoint()?;
        let Ok(instruction) = self.decoder.decode_typed(self.bytes, self.address) else {
            return Ok(None);
        };
        let length = instruction.length().get();
        let Some(remaining) = self.bytes.get(usize::from(length)..) else {
            return Ok(None);
        };
        let Some(following) = self
            .address
            .get()
            .checked_add(u64::from(length))
            .map(VirtualAddress::new)
        else {
            return Ok(None);
        };
        let address = self.address;
        self.bytes = remaining;
        self.address = following;
        Ok(Some((address, instruction)))
    }

    pub(super) fn next_sequential(
        &mut self,
        budget: &PassBudget<'_>,
    ) -> Result<Option<TypedInstruction>, PassStop> {
        Ok(self.next(budget)?.and_then(|(_, instruction)| {
            (instruction.control_flow() == Some(ControlFlow::Next)).then_some(instruction)
        }))
    }
}
