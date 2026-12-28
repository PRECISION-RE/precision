use precision_binary_model::{
    FileOffset, InputIdentity, InputIdentityHasher, StageAddress, StageMapping, VirtualAddress,
};
use precision_claims::{Element, ScopedResolvedFacts};
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ScopedMemory};

use super::return_fact_replay_error::ReturnFactReplayError;
use crate::JournalError;

#[cfg(test)]
mod tests;

const WITNESS_DOMAIN: &[u8] = b"precision.no-return-facts.v1";

#[cfg(any(test, feature = "test-support"))]
pub(super) fn empty_witness_for_fixtures() -> InputIdentity {
    let mut hasher = InputIdentityHasher::new();
    hasher.update(WITNESS_DOMAIN);
    hasher.update(&0_u64.to_be_bytes());
    hasher.finish()
}

/// Ordered return facts and the witness of those exact addresses.
#[derive(Debug)]
pub(super) struct NativeReturnFacts {
    addresses: Vec<VirtualAddress>,
    witness: InputIdentity,
}

impl NativeReturnFacts {
    /// Derives the mapped set from the scoped effective facts of the selected input.
    ///
    /// The caller owns authentication of the snapshot and actual hosted mapping.
    pub(super) fn collect(
        input: InputIdentity,
        mapping: &StageMapping,
        facts: &ScopedResolvedFacts<'_, '_, '_, PassContext>,
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, PassStop> {
        let context = budget.context();
        let memory = ScopedMemory::new(context);
        let _work = memory.reserve(
            (size_of::<InputIdentityHasher>() + size_of::<usize>() + size_of::<u64>()) as u64,
        )?;
        budget.charge_storage::<Self>(0)?;
        let mut count = 0_usize;
        visit(input, mapping, facts, context, |_| {
            budget.charge_entries(1)?;
            budget.charge_payload(size_of::<VirtualAddress>())?;
            count = count.checked_add(1).ok_or_else(|| {
                context
                    .resources()
                    .resource_refusal(ResourceBoundError::AccountingOverflow {
                        bound: ResourceBound::EntryCount,
                        current: count as u64,
                        additional: 1,
                    })
            })?;
            Ok(())
        })?;
        let encoded_count = u64::try_from(count).map_err(PassStop::failed)?;
        let mut addresses = Vec::new();
        addresses
            .try_reserve_exact(count)
            .map_err(JournalError::NativeReturnFactsAllocation)
            .map_err(PassStop::failed)?;
        let mut hasher = InputIdentityHasher::new();
        hasher.update(WITNESS_DOMAIN);
        hasher.update(&encoded_count.to_be_bytes());
        visit(input, mapping, facts, context, |address| {
            if addresses.len() == count {
                return Err(PassStop::failed(ReturnFactReplayError { expected: count }));
            }
            addresses.push(address);
            hasher.update(&address.get().to_be_bytes());
            Ok(())
        })?;
        if addresses.len() != count {
            return Err(PassStop::failed(ReturnFactReplayError { expected: count }));
        }
        context.checkpoint()?;
        Ok(Self {
            addresses,
            witness: hasher.finish(),
        })
    }

    pub(super) fn addresses(&self) -> &[VirtualAddress] {
        &self.addresses
    }

    pub(super) const fn witness(&self) -> InputIdentity {
        self.witness
    }
}

fn visit(
    input: InputIdentity,
    mapping: &StageMapping,
    facts: &ScopedResolvedFacts<'_, '_, '_, PassContext>,
    context: &PassContext,
    mut consume: impl FnMut(VirtualAddress) -> Result<(), PassStop>,
) -> Result<(), PassStop> {
    let mut previous = None;
    context.checkpoint()?;
    for segment in mapping.segments() {
        context.checkpoint()?;
        let file = segment.file();
        let start = Element::new(input, StageAddress::FileImage(file.start()));
        let end = Element::new(
            input,
            StageAddress::FileImage(FileOffset::new(file.end_exclusive())),
        );
        for fact in facts.elements_in_range(start..end, &mut || context.checkpoint())? {
            context.checkpoint()?;
            if !fact.proves_no_return() {
                continue;
            }
            let Some(StageAddress::FileImage(offset)) = fact.fact().element().address() else {
                continue;
            };
            let Some(address) = segment.file_offset_to_runtime_address(offset) else {
                continue;
            };
            if previous != Some(address) {
                consume(address)?;
                previous = Some(address);
            }
        }
    }
    Ok(())
}
