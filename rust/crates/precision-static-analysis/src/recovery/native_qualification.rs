use crate::qualification::ReferenceSource;
use crate::{
    NativeQualification, NativeQualificationError, NativeQualificationRefusal as Refusal,
    NativeReference, NativeReturnQuery, NoReturnFunctions, QualificationRequest,
};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{CrossReferenceKind, Element, FactKey, FactKind, ReadSelector};
use precision_decoder::{AddressOperandKind, ControlFlow, DecodedInstruction, Decoder};
use precision_pass_host::{PassBudget, PassContext, PassStop};
use std::collections::BTreeSet;

/// Qualifies only real rooted mapped instruction references, independently of report shape.
///
/// # Errors
/// Input identity mismatch, cooperative deadline or resource admission refusal.
pub fn qualify_native(
    request: QualificationRequest<'_>,
    context: &PassContext,
) -> Result<NativeQualification, NativeQualificationError> {
    qualify_native_with_budget(request, &mut PassBudget::new(context))
}

/// Rooted native evidence charged to the caller's existing pass budget and deadline.
///
/// # Errors
/// Input identity mismatch, cooperative deadline or cumulative resource admission refusal.
pub fn qualify_native_with_budget(
    request: QualificationRequest<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<NativeQualification, NativeQualificationError> {
    let QualificationRequest {
        image,
        bytes,
        decoder,
        additional_entries,
        no_return_functions,
    } = request;
    verify_input_identity(image, bytes, budget)?;
    let seeds = super::seeds::collect(image, bytes, &[], budget)?;
    let mut queue = super::seeds::entry_addresses(&seeds, budget)?;
    let mut visited = BTreeSet::new();
    let mut qualification = NativeQualification {
        references: Vec::new(),
        return_reads: Vec::new(),
        return_queries: Vec::new(),
        mapping: crate::mapping_identity(image.mapping())?,
        refusals: Vec::new(),
    };
    while let Some(address) = queue.pop_first() {
        budget.checkpoint()?;
        if visited.contains(&address) {
            continue;
        }
        budget.charge::<VirtualAddress>(0)?;
        visited.insert(address);
        let Some((instruction, backing)) =
            decode_rooted_instruction(image, bytes, address, decoder, &mut qualification, budget)?
        else {
            continue;
        };
        let (witness, next) =
            match instruction_source(image, address, instruction.length().get(), backing, bytes) {
                Ok(witness) => witness,
                Err(cause) => {
                    refusal(&mut qualification, cause, budget)?;
                    continue;
                }
            };
        let Some(flow) = instruction.control_flow() else {
            refusal(
                &mut qualification,
                Refusal::PresentationOnly { address },
                budget,
            )?;
            continue;
        };
        operand_references(
            &mut qualification,
            &witness,
            instruction.address_operands(),
            budget,
        )?;
        if let Some(target) = flow.direct_target() {
            let kind = if matches!(flow, ControlFlow::DirectCall(_)) {
                CrossReferenceKind::Call
            } else {
                CrossReferenceKind::Jump
            };
            add_reference(&mut qualification, &witness, target, kind, budget)?;
            enqueue(target, &mut queue, &visited, budget)?;
        }
        let suppressed = if let ControlFlow::DirectCall(target) = flow {
            record_return_query(
                &mut qualification,
                &witness,
                target,
                no_return_functions,
                budget,
            )?
        } else {
            false
        };
        let continuation = flow.has_fallthrough() && !suppressed;
        if continuation {
            enqueue(next, &mut queue, &visited, budget)?;
        }
    }
    refuse_unrooted_candidates(&mut qualification, additional_entries, &visited, budget)?;
    qualification.return_reads.sort_unstable();
    qualification.return_reads.dedup();
    qualification.return_queries.sort_unstable();
    qualification.return_queries.dedup();
    Ok(qualification)
}

fn verify_input_identity(
    image: &precision_loader::LoadedImage,
    bytes: &[u8],
    budget: &mut PassBudget<'_>,
) -> Result<(), NativeQualificationError> {
    budget.checkpoint()?;
    let actual = InputIdentity::of_content(bytes);
    budget.checkpoint()?;
    if actual != image.identity() {
        return Err(NativeQualificationError::InputMismatch {
            expected: image.identity(),
            actual,
        });
    }
    Ok(())
}

fn decode_rooted_instruction<'a>(
    image: &'a precision_loader::LoadedImage,
    bytes: &'a [u8],
    address: VirtualAddress,
    decoder: &dyn Decoder,
    qualification: &mut NativeQualification,
    budget: &mut PassBudget<'_>,
) -> Result<Option<(DecodedInstruction, &'a [u8])>, PassStop> {
    let Some(backing) = image.executable_bytes_at(bytes, address) else {
        refusal(qualification, Refusal::NotExecutable { address }, budget)?;
        return Ok(None);
    };
    match decoder.decode(backing, address) {
        Ok(instruction) => Ok(Some((instruction, backing))),
        Err(source) => {
            refusal(qualification, Refusal::Decode { address, source }, budget)?;
            Ok(None)
        }
    }
}

fn refuse_unrooted_candidates(
    qualification: &mut NativeQualification,
    candidates: &[VirtualAddress],
    visited: &BTreeSet<VirtualAddress>,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    for &address in candidates {
        budget.checkpoint()?;
        if !visited.contains(&address) {
            refusal(qualification, Refusal::UnprovenRoot { address }, budget)?;
        }
    }
    Ok(())
}

fn record_return_query(
    qualification: &mut NativeQualification,
    witness: &ReferenceSource<'_>,
    target: VirtualAddress,
    no_return_functions: NoReturnFunctions<'_>,
    budget: &mut PassBudget<'_>,
) -> Result<bool, PassStop> {
    budget.charge::<VirtualAddress>(0)?;
    qualification.return_reads.push(target);
    budget.charge::<NativeReturnQuery>(0)?;
    let selector = match witness
        .image
        .mapping()
        .runtime_address_to_file_offset(target)
    {
        Ok(offset) => ReadSelector::Fact {
            fact: FactKey::builder()
                .element(Element::new(
                    witness.image.identity(),
                    StageAddress::FileImage(offset),
                ))
                .kind(FactKind::NoReturn)
                .build(),
        },
        Err(_) => ReadSelector::Unmapped {
            input: witness.image.identity(),
            address: target,
            mapping: qualification.mapping,
            kind: FactKind::NoReturn,
        },
    };
    let suppressed = no_return_functions.contains(target);
    qualification.return_queries.push(
        NativeReturnQuery::builder()
            .selector(selector)
            .suppressed(suppressed)
            .build(),
    );
    Ok(suppressed)
}

fn instruction_source<'a>(
    image: &'a precision_loader::LoadedImage,
    address: VirtualAddress,
    length: u8,
    backing: &'a [u8],
    input: &[u8],
) -> Result<(ReferenceSource<'a>, VirtualAddress), Refusal> {
    let instruction_bytes = backing
        .get(..usize::from(length))
        .filter(|bytes| !bytes.is_empty())
        .ok_or(Refusal::InvalidLength {
            address,
            length,
            available: backing.len(),
        })?;
    let next = address
        .get()
        .checked_add(u64::from(length))
        .map(VirtualAddress::new)
        .ok_or(Refusal::AddressOverflow { address, length })?;
    let source = image
        .mapping()
        .runtime_address_to_file_offset(address)
        .map_err(|source| Refusal::Mapping { address, source })?;
    for offset in 0..u64::from(length) {
        let mapped = image
            .mapping()
            .runtime_address_to_file_offset(VirtualAddress::new(address.get() + offset))
            .map_err(|source| Refusal::Mapping { address, source })?;
        if mapped.get().checked_sub(source.get()) != Some(offset) {
            return Err(Refusal::Noncontiguous {
                address,
                first: source,
                last: mapped,
                length,
            });
        }
    }
    let file_bytes = usize::try_from(source.get())
        .ok()
        .and_then(|start| {
            start
                .checked_add(usize::from(length))
                .and_then(|end| input.get(start..end))
        })
        .ok_or(Refusal::BackingUnavailable {
            address,
            file_offset: source,
            length,
        })?;
    if file_bytes != instruction_bytes {
        return Err(Refusal::BackingMismatch {
            address,
            file_offset: source,
            length,
        });
    }
    Ok((
        ReferenceSource::builder()
            .image(image)
            .address(address)
            .source(source)
            .bytes(instruction_bytes)
            .build(),
        next,
    ))
}

fn operand_references(
    qualification: &mut NativeQualification,
    witness: &ReferenceSource<'_>,
    operands: &[precision_decoder::AddressOperand],
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    for operand in operands {
        match operand.kind() {
            AddressOperandKind::Immediate => {
                if witness
                    .image
                    .mapping()
                    .runtime_address_to_file_offset(operand.address())
                    .is_ok()
                {
                    refusal(
                        qualification,
                        Refusal::Immediate {
                            address: witness.address,
                            target: operand.address(),
                        },
                        budget,
                    )?;
                }
            }
            AddressOperandKind::Memory => add_reference(
                qualification,
                witness,
                operand.address(),
                CrossReferenceKind::Data,
                budget,
            )?,
        }
    }
    Ok(())
}

fn enqueue(
    address: VirtualAddress,
    queue: &mut BTreeSet<VirtualAddress>,
    visited: &BTreeSet<VirtualAddress>,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    if !visited.contains(&address) && !queue.contains(&address) {
        budget.queue(queue.len().checked_add(1).ok_or_else(|| {
            PassStop::from(
                precision_resource_bounds::ResourceBoundError::AccountingOverflow {
                    bound: precision_resource_bounds::ResourceBound::QueueLength,
                    current: queue.len() as u64,
                    additional: 1,
                },
            )
        })?)?;
        budget.charge::<VirtualAddress>(0)?;
        queue.insert(address);
    }
    Ok(())
}

fn refusal(
    qualification: &mut NativeQualification,
    refused: Refusal,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    budget.charge::<Refusal>(0)?;
    qualification.refusals.push(refused);
    Ok(())
}

fn add_reference(
    qualification: &mut NativeQualification,
    witness: &ReferenceSource<'_>,
    target: VirtualAddress,
    kind: CrossReferenceKind,
    budget: &mut PassBudget<'_>,
) -> Result<(), PassStop> {
    let ReferenceSource {
        image,
        address,
        source,
        bytes,
    } = *witness;
    match image.mapping().runtime_address_to_file_offset(target) {
        Ok(target) => {
            budget.charge::<NativeReference>(bytes.len())?;
            qualification.references.push(
                NativeReference::builder()
                    .input(image.identity())
                    .instruction(address)
                    .source(StageAddress::FileImage(source))
                    .target(StageAddress::FileImage(target))
                    .kind(kind)
                    .bytes(bytes.to_vec())
                    .build(),
            );
        }
        Err(source) => refusal(qualification, Refusal::Mapping { address, source }, budget)?,
    }
    Ok(())
}
