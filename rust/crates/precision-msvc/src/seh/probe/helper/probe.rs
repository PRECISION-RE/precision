use super::super::super::{Seh4Registration, Seh4RegistrationHelper};
use super::super::frame_record;
use super::super::registration_cursor::RegistrationCursor;
use super::constants::{COOKIE_OPERAND_OFFSET, NEAR_CALL_BYTES, NEAR_CALL_OPCODE};
use super::encoding::HelperEncoding;
use precision_binary_model::VirtualAddress;
use precision_decoder::{ControlFlow, Decoder};
use precision_loader::{LoadedImage, Machine};
use precision_pass_host::{PassBudget, PassStop};

/// Complete canonical helper setup with caller-owned registration provenance.
///
/// # Errors
/// The original pass deadline or cumulative admission refusal.
pub fn probe_seh4_helper_registration(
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
    let Some(encoded) = image.executable_bytes_at(bytes, entry) else {
        return Ok(None);
    };
    let mut caller = RegistrationCursor::builder()
        .bytes(encoded)
        .address(entry)
        .decoder(decoder)
        .build();
    let Some(stack_allocation_bytes) = caller
        .next_sequential(budget)?
        .and_then(|instruction| instruction.pushed_immediate())
    else {
        return Ok(None);
    };
    let Some(descriptor) = caller
        .next_sequential(budget)?
        .and_then(|instruction| instruction.pushed_immediate())
    else {
        return Ok(None);
    };
    let Some((instruction, call)) = caller.next(budget)? else {
        return Ok(None);
    };
    if usize::from(call.length().get()) != NEAR_CALL_BYTES
        || image
            .executable_bytes_at(bytes, instruction)
            .and_then(|bytes| bytes.first())
            .copied()
            != Some(NEAR_CALL_OPCODE)
    {
        return Ok(None);
    }
    let Some(ControlFlow::DirectCall(helper_entry)) = call.control_flow() else {
        return Ok(None);
    };
    let Some(helper_bytes) = image.executable_bytes_at(bytes, helper_entry) else {
        return Ok(None);
    };
    let Some(encoding) = HelperEncoding::of(helper_bytes) else {
        return Ok(None);
    };
    let Some((handler, registration_instruction, displacement)) =
        probe_body(decoder, helper_bytes, helper_entry, encoding, budget)?
    else {
        return Ok(None);
    };
    let Some(cookie) = helper_bytes
        .get(COOKIE_OPERAND_OFFSET..COOKIE_OPERAND_OFFSET + size_of::<u32>())
        .and_then(|bytes| bytes.try_into().ok())
        .map(u32::from_le_bytes)
    else {
        return Ok(None);
    };
    budget.charge::<Seh4Registration>(0)?;
    Ok(Some(
        Seh4Registration::builder()
            .entry(entry)
            .descriptor(VirtualAddress::new(u64::from(descriptor)))
            .handler(handler)
            .instruction(instruction)
            .try_level_displacement(displacement)
            .helper(
                Seh4RegistrationHelper::builder()
                    .entry(helper_entry)
                    .registration_instruction(registration_instruction)
                    .stack_allocation_bytes(stack_allocation_bytes)
                    .security_cookie(VirtualAddress::new(u64::from(cookie)))
                    .stores_gs_cookie(encoding.stores_gs_cookie)
                    .build(),
            )
            .build(),
    ))
}

fn probe_body(
    decoder: &dyn Decoder,
    bytes: &[u8],
    entry: VirtualAddress,
    encoding: HelperEncoding,
    budget: &PassBudget<'_>,
) -> Result<Option<(VirtualAddress, VirtualAddress, i32)>, PassStop> {
    let Some(bytes) = bytes.get(..encoding.length) else {
        return Ok(None);
    };
    let mut cursor = RegistrationCursor::builder()
        .bytes(bytes)
        .address(entry)
        .decoder(decoder)
        .build();
    let Some(handler) = cursor
        .next_sequential(budget)?
        .and_then(|instruction| instruction.pushed_immediate())
    else {
        return Ok(None);
    };
    let Some(registration) = u64::try_from(encoding.registration_offset)
        .ok()
        .and_then(|offset| entry.get().checked_add(offset))
        .map(VirtualAddress::new)
    else {
        return Ok(None);
    };
    let mut previous_address = None;
    let mut displacement = None;
    loop {
        let Some((address, instruction)) = cursor.next(budget)? else {
            return Ok(None);
        };
        if instruction.control_flow() == Some(ControlFlow::Return) {
            let Some(offset) = cursor.address().get().checked_sub(entry.get()) else {
                return Ok(None);
            };
            return Ok(displacement
                .filter(|_| usize::try_from(offset).ok() == Some(encoding.length))
                .map(|displacement| {
                    (
                        VirtualAddress::new(u64::from(handler)),
                        registration,
                        displacement,
                    )
                }));
        }
        if instruction.control_flow() != Some(ControlFlow::Next) {
            return Ok(None);
        }
        if address == registration {
            let Some(store) = frame_record::fs_zero_store(&instruction) else {
                return Ok(None);
            };
            displacement = frame_record::try_level_displacement(previous_address, store);
        }
        previous_address = instruction.register_address();
    }
}
