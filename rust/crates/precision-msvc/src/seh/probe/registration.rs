use super::super::{SEH4_TOPMOST_TRY_LEVEL, Seh4Registration};
use super::frame_record;
use precision_binary_model::VirtualAddress;
use precision_decoder::{Decoder, ProloguePattern};
use precision_loader::{LoadedImage, Machine};
use precision_pass_host::{PassBudget, PassStop};

/// Probe an inline FS:0 registration or a complete helper-generated frame setup.
///
/// Scope-table and handler values remain unvalidated hypotheses.
///
/// # Errors
/// The caller's original deadline or resource admission refusal.
pub fn probe_seh4_registration(
    image: &LoadedImage,
    bytes: &[u8],
    decoder: &dyn Decoder,
    entry: VirtualAddress,
    budget: &mut PassBudget<'_>,
) -> Result<Option<Seh4Registration>, PassStop> {
    budget.checkpoint()?;
    if image.machine() != Machine::I386 {
        return Ok(None);
    }
    if let Some(registration) = probe_inline_registration(image, bytes, decoder, entry, budget)? {
        return Ok(Some(registration));
    }
    super::helper::probe_seh4_helper_registration(image, bytes, decoder, entry, budget)
}

fn probe_inline_registration(
    image: &LoadedImage,
    bytes: &[u8],
    decoder: &dyn Decoder,
    entry: VirtualAddress,
    budget: &mut PassBudget<'_>,
) -> Result<Option<Seh4Registration>, PassStop> {
    let Some(encoded) = image.executable_bytes_at(bytes, entry) else {
        return Ok(None);
    };
    let Some(prologue) = decoder.probe_function_prologue(encoded, entry) else {
        return Ok(None);
    };
    if !matches!(
        prologue.pattern,
        ProloguePattern::FramePointer | ProloguePattern::HotpatchFramePointer
    ) {
        return Ok(None);
    }
    let Some(remaining) = encoded.get(usize::from(prologue.length.get())..) else {
        return Ok(None);
    };
    let Some(address) = entry
        .get()
        .checked_add(u64::from(prologue.length.get()))
        .map(VirtualAddress::new)
    else {
        return Ok(None);
    };
    let mut cursor = super::registration_cursor::RegistrationCursor::builder()
        .bytes(remaining)
        .address(address)
        .decoder(decoder)
        .build();
    let Some(initial) = cursor.next_sequential(budget)? else {
        return Ok(None);
    };
    if initial.pushed_immediate() != Some(SEH4_TOPMOST_TRY_LEVEL.cast_unsigned()) {
        return Ok(None);
    }
    let Some(descriptor) = cursor
        .next_sequential(budget)?
        .and_then(|typed| typed.pushed_immediate())
    else {
        return Ok(None);
    };
    let Some(handler) = cursor
        .next_sequential(budget)?
        .and_then(|typed| typed.pushed_immediate())
    else {
        return Ok(None);
    };
    let mut previous_address = None;
    loop {
        let instruction_address = cursor.address();
        let Some(instruction) = cursor.next_sequential(budget)? else {
            return Ok(None);
        };
        if let Some(store) = frame_record::fs_zero_store(&instruction) {
            let Some(displacement) = frame_record::try_level_displacement(previous_address, store)
            else {
                return Ok(None);
            };
            budget.charge::<Seh4Registration>(0)?;
            return Ok(Some(
                Seh4Registration::builder()
                    .entry(entry)
                    .descriptor(VirtualAddress::new(u64::from(descriptor)))
                    .handler(VirtualAddress::new(u64::from(handler)))
                    .instruction(instruction_address)
                    .try_level_displacement(displacement)
                    .build(),
            ));
        }
        previous_address = instruction.register_address();
    }
}
