use precision_binary_model::{VirtualAddress, X86Register32};
use precision_cpp::ExceptionRegistration;
use precision_decoder::{ControlFlow, Decoder};
use precision_loader::{LoadedImage, Machine};
use precision_msvc::{
    MsvcMetadata, MsvcMetadataDiagnostic, MsvcMetadataRecovery, MsvcRecoveryError,
};
use precision_pass_host::{PassBudget, PassStop};
use std::collections::BTreeSet;

pub(super) fn recover(
    image: &LoadedImage,
    bytes: &[u8],
    decoder: &dyn Decoder,
    provider: &dyn MsvcMetadata,
    metadata: &mut MsvcMetadataRecovery,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    if image.machine() != Machine::I386 {
        return Ok(());
    }
    let mut refused = BTreeSet::new();
    for section in image
        .sections()
        .iter()
        .filter(|section| section.permissions().executable())
    {
        let encoded = image.section_bytes(bytes, section);
        let start = section.runtime_range().start().get();
        for offset in 0..encoded.len() {
            budget.checkpoint()?;
            let address = VirtualAddress::new(start.saturating_add(offset as u64));
            let Some((descriptor, handler)) = encoded
                .get(offset..)
                .and_then(|tail| registration(decoder, tail, address))
            else {
                continue;
            };
            if refused.contains(&descriptor) {
                continue;
            }
            let registration = ExceptionRegistration::builder()
                .instruction(address)
                .handler(handler)
                .build();
            if let Some(function) = metadata
                .exception_functions
                .iter_mut()
                .find(|function| function.descriptor == descriptor)
            {
                budget.charge::<ExceptionRegistration>(0)?;
                function.registrations.push(registration);
                continue;
            }
            match provider.recover_exception(image, bytes, descriptor, budget) {
                Ok(Some(mut function)) => {
                    budget.charge::<ExceptionRegistration>(0)?;
                    function.registrations.push(registration);
                    metadata.exception_functions.push(function);
                }
                Ok(None) => {}
                Err(MsvcRecoveryError::Metadata(cause)) => {
                    budget.charge::<MsvcMetadataDiagnostic>(0)?;
                    metadata.diagnostics.push(
                        MsvcMetadataDiagnostic::builder()
                            .address(descriptor)
                            .cause(cause)
                            .build(),
                    );
                    budget.charge::<VirtualAddress>(0)?;
                    refused.insert(descriptor);
                }
                Err(MsvcRecoveryError::Stop(stop)) => return Err(stop),
            }
        }
    }
    metadata
        .exception_functions
        .sort_by_key(|function| function.descriptor);
    metadata
        .diagnostics
        .sort_by_key(|diagnostic| diagnostic.address);
    Ok(())
}

fn registration(
    decoder: &dyn Decoder,
    bytes: &[u8],
    address: VirtualAddress,
) -> Option<(VirtualAddress, VirtualAddress)> {
    let instruction = decoder.decode_typed(bytes, address).ok()?;
    let assignment = instruction.register_immediate()?;
    if assignment.register != X86Register32::Eax {
        return None;
    }
    let length = usize::from(instruction.length().get());
    let next = VirtualAddress::new(address.get().checked_add(length as u64)?);
    let jump = decoder.decode_typed(bytes.get(length..)?, next).ok()?;
    let ControlFlow::DirectJump(handler) = jump.control_flow()? else {
        return None;
    };
    Some((VirtualAddress::new(u64::from(assignment.value)), handler))
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_decoder_iced_x86::IcedDecoder;
    use precision_loader::Loader;
    use precision_loader_object::ObjectLoader;
    use precision_msvc_pelite::PeliteMsvcMetadata;
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn exception_discovery_itself_obeys_entry_memory_and_deadline_bounds() {
        let bytes = precision_fixtures::msvc_exceptions_image();
        let image = ObjectLoader
            .load(&bytes, &ResourceBounds::default())
            .unwrap();
        for bounds in [
            ResourceBounds::builder().entry_count(1).build(),
            ResourceBounds::builder().pass_memory_bytes(0).build(),
            ResourceBounds::builder().pass_time_budget_ms(0).build(),
        ] {
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                crate::RecursiveAnalysis::resource_declarations_for(Some(&PeliteMsvcMetadata)),
            );
            assert!(
                recover(
                    &image,
                    &bytes,
                    &IcedDecoder,
                    &PeliteMsvcMetadata,
                    &mut MsvcMetadataRecovery::default(),
                    &mut PassBudget::new(&context)
                )
                .is_err()
            );
        }
    }
}
