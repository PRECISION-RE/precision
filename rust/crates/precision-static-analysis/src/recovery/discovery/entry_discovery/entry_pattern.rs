use crate::{SeedEvidence, SeedOrigin};
use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, Decoder, PointerWidth, ProloguePattern};
use std::collections::BTreeSet;
use std::num::NonZeroU8;

/// Encoded entry hypothesis with its exact supporting source.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub(in crate::recovery) struct EntryPattern {
    pub(in crate::recovery) length: NonZeroU8,
    pub(in crate::recovery) evidence: SeedEvidence,
    /// What must surround the bytes, which do not state an entry alone.
    pub(in crate::recovery) context: RequiredContext,
}

/// Evidence around a pattern that its bytes lack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::recovery) enum RequiredContext {
    /// The bytes are rare enough in other code and in data.
    Nothing,
    /// The bytes are complete code that functions also hold, so nothing may continue into them.
    Boundary,
    /// The bytes are common, so a function must surely be able to start there and a routine must stand.
    Routine,
}

#[cfg(test)]
mod tests;

impl EntryPattern {
    pub(in crate::recovery) fn probe(
        decoder: &dyn Decoder,
        bytes: &[u8],
        address: VirtualAddress,
        import_slots: &BTreeSet<VirtualAddress>,
    ) -> Option<Self> {
        if !import_slots.is_empty()
            && let Ok(instruction) = decoder.decode_typed(bytes, address)
            && instruction.indirect_pointer_width() == Some(PointerWidth::Bits32)
            && let Some(ControlFlow::IndirectJump(Some(slot))) = instruction.control_flow()
            && import_slots.contains(&slot)
        {
            return Some(
                Self::builder()
                    .length(NonZeroU8::new(instruction.length().get())?)
                    .context(RequiredContext::Boundary)
                    .evidence(
                        SeedEvidence::builder()
                            .origin(SeedOrigin::ImportThunk)
                            .source(slot)
                            .build(),
                    )
                    .build(),
            );
        }
        let prologue = decoder.probe_function_prologue(bytes, address)?;
        Some(
            Self::builder()
                .length(prologue.length)
                .context(match prologue.pattern {
                    ProloguePattern::EnterFrame => RequiredContext::Routine,
                    ProloguePattern::FramePointer | ProloguePattern::HotpatchFramePointer => {
                        RequiredContext::Nothing
                    }
                })
                .evidence(
                    SeedEvidence::builder()
                        .origin(SeedOrigin::ProloguePattern)
                        .source(address)
                        .build(),
                )
                .build(),
        )
    }
}
