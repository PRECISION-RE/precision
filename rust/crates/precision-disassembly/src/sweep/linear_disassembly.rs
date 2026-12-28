use precision_binary_model::VirtualAddress;
use precision_decoder::{AddressOperand, Decoder, Operand};
use precision_pass_host::{Pass, PassBudget, PassContext, PassIdentity, PassStop};

use super::SweepEntry;
use super::disassembly::Disassembly;
use super::error::SweepError;
use super::linear_sweep::LinearSweep;
use crate::DisassemblyDocument;

/// The pass that sweeps a run of bytes linearly and keeps every entry.
///
/// Admits retained entries and complete presentation under one cumulative logical budget.
#[derive(Debug)]
pub struct LinearDisassembly<'a> {
    identity: PassIdentity,
    sweep: LinearSweep<'a>,
    start: VirtualAddress,
    limit: Option<usize>,
}

#[bon::bon]
impl<'a> LinearDisassembly<'a> {
    /// The pass `identity` that sweeps `bytes`, the first of which sits at `start`, through `decoder`.
    ///
    /// With a `limit`, the sweep stops after that many entries and costs no more than they do.
    ///
    /// # Errors
    ///
    /// [`SweepError::RangeOverflowsAddressSpace`] when the addresses of the bytes pass the 64-bit space.
    #[builder]
    pub fn new(
        identity: PassIdentity,
        decoder: &'a dyn Decoder,
        bytes: &'a [u8],
        start: VirtualAddress,
        limit: Option<usize>,
    ) -> Result<Self, SweepError> {
        Ok(Self {
            identity,
            sweep: LinearSweep::builder()
                .decoder(decoder)
                .bytes(bytes)
                .start(start)
                .build()?,
            start,
            limit,
        })
    }
}

impl Pass for LinearDisassembly<'_> {
    type Output = Disassembly;

    fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        PassBudget::resource_declarations()
    }

    fn run(
        &self,
        context: &PassContext,
    ) -> Result<std::ops::ControlFlow<(), Disassembly>, PassStop> {
        let mut entries = Vec::new();
        let mut budget = PassBudget::new(context);
        for entry in self.sweep.clone().take(self.limit.unwrap_or(usize::MAX)) {
            budget.charge::<SweepEntry>(0)?;
            if let SweepEntry::Instruction { instruction, .. } = &entry {
                budget.charge_payload(instruction.mnemonic().as_str().len())?;
                for operand in instruction.operands() {
                    budget.charge_payload(size_of::<Operand>())?;
                    budget.charge_payload(operand.text().len())?;
                }
                for _ in instruction.address_operands() {
                    budget.charge_payload(size_of::<AddressOperand>())?;
                }
            }
            entries.push(entry);
        }
        let document =
            DisassemblyDocument::from_entries(&entries, &mut budget).map_err(PassStop::from)?;
        Ok(std::ops::ControlFlow::Continue(
            Disassembly::builder()
                .start(self.start)
                .entries(entries)
                .document(document)
                .build(),
        ))
    }
}
