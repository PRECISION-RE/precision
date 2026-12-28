//! Complete canonical helper setup and original caller instruction provenance.

use precision_binary_model::VirtualAddress;
use precision_decoder::{DecodeError, DecodedInstruction, Decoder, TypedInstruction};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::msvc_seh4_helper_image;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc::{Seh4Registration, probe_seh4_registration};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::{ResourceBound, ResourceBounds};

#[derive(Debug)]
struct NoSemanticDecoder;

impl Decoder for NoSemanticDecoder {
    fn name(&self) -> &'static str {
        "no-operand-semantics"
    }

    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        IcedDecoder.decode(bytes, address)
    }

    fn decode_typed(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<TypedInstruction, DecodeError> {
        Ok(TypedInstruction::builder()
            .length(IcedDecoder.decode_typed(bytes, address)?.length())
            .build())
    }
}

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations())
}

fn probe(bytes: &[u8]) -> Result<Option<Seh4Registration>, Box<dyn std::error::Error>> {
    let bounds = ResourceBounds::default();
    let image = ObjectLoader.load(bytes, &bounds)?;
    Ok(probe_seh4_registration(
        &image,
        bytes,
        &IcedDecoder,
        VirtualAddress::new(0x0040_1010),
        &mut PassBudget::new(&context(bounds)),
    )?)
}

#[test]
fn both_complete_helpers_preserve_caller_and_callee_fields_without_cookie_dereferencing() {
    for stores_gs_cookie in [false, true] {
        let bytes = msvc_seh4_helper_image(stores_gs_cookie);
        let frame = probe(&bytes).unwrap().unwrap();
        assert_eq!(frame.entry, VirtualAddress::new(0x0040_1010));
        assert_eq!(frame.instruction, VirtualAddress::new(0x0040_1017));
        assert_eq!(frame.descriptor, VirtualAddress::new(0x0040_11a0));
        assert_eq!(frame.handler, VirtualAddress::new(0x0040_1090));
        assert_eq!(frame.try_level_displacement, -4);
        let helper = frame.helper.unwrap();
        assert_eq!(helper.entry, VirtualAddress::new(0x0040_1030));
        assert_eq!(helper.stack_allocation_bytes, 20);
        assert_eq!(helper.security_cookie, VirtualAddress::new(0x0040_11c0));
        assert_eq!(helper.stores_gs_cookie, stores_gs_cookie);
        assert_eq!(
            helper.registration_instruction,
            VirtualAddress::new(if stores_gs_cookie {
                0x0040_1071
            } else {
                0x0040_106e
            })
        );
        let restored: Seh4Registration =
            serde_json::from_slice(&serde_json::to_vec(&frame).unwrap()).unwrap();
        assert_eq!(restored, frame);
    }
}

#[test]
fn variable_handler_cookie_scope_and_stack_fields_keep_their_exact_unsigned_values() {
    let mut bytes = msvc_seh4_helper_image(false);
    bytes[0x210..0x21f].copy_from_slice(&[
        0x68, 0xff, 0xff, 0xff, 0xff, 0x68, 0xff, 0xff, 0xff, 0xff, 0xe8, 0x11, 0, 0, 0,
    ]);
    bytes[0x231..0x235].fill(0);
    bytes[0x24e..0x252].copy_from_slice(&u32::MAX.to_le_bytes());
    let frame = probe(&bytes).unwrap().unwrap();
    assert_eq!(frame.descriptor, VirtualAddress::new(u64::from(u32::MAX)));
    assert_eq!(frame.handler, VirtualAddress::new(0));
    let helper = frame.helper.unwrap();
    assert_eq!(helper.stack_allocation_bytes, u32::MAX);
    assert_eq!(
        helper.security_cookie,
        VirtualAddress::new(u64::from(u32::MAX))
    );
}

#[test]
fn every_non_pointer_helper_byte_and_every_truncated_prefix_is_required() {
    for stores_gs_cookie in [false, true] {
        let bytes = msvc_seh4_helper_image(stores_gs_cookie);
        let length = if stores_gs_cookie { 72 } else { 69 };
        for offset in 0..length {
            if !(1..5).contains(&offset) && !(30..34).contains(&offset) {
                let mut changed = bytes.clone();
                changed[0x230 + offset] ^= 1;
                assert_eq!(
                    probe(&changed).unwrap(),
                    None,
                    "changed helper byte {offset}"
                );
            }
            let mut truncated = bytes.clone();
            truncated[0x230 + offset..0x230 + length].fill(0xcc);
            assert_eq!(probe(&truncated).unwrap(), None, "helper prefix {offset}");
        }
    }
}

#[test]
fn subword_nonadjacent_indirect_and_unmapped_caller_forms_supply_no_helper_frame() {
    for (offset, replacement) in [(0x210, 0x66), (0x212, 0x90), (0x217, 0xff)] {
        let mut bytes = msvc_seh4_helper_image(false);
        bytes[offset] = replacement;
        assert_eq!(probe(&bytes).unwrap(), None);
    }
    let mut bytes = msvc_seh4_helper_image(false);
    bytes[0x218..0x21c].copy_from_slice(&i32::MAX.to_le_bytes());
    assert_eq!(probe(&bytes).unwrap(), None);
    let mut subword_call = msvc_seh4_helper_image(false);
    subword_call[0x217..0x21b].copy_from_slice(&[0x66, 0xe8, 0x15, 0]);
    assert_eq!(probe(&subword_call).unwrap(), None);
}

#[test]
fn original_memory_cardinality_and_deadline_refusals_survive_helper_probing() {
    let bytes = msvc_seh4_helper_image(false);
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    for bounds in [
        ResourceBounds::builder().entry_count(1).build(),
        ResourceBounds::builder().pass_memory_bytes(1).build(),
        ResourceBounds::builder().pass_time_budget_ms(0).build(),
    ] {
        let context = context(bounds);
        let mut budget = PassBudget::new(&context);
        if bounds.limit(ResourceBound::EntryCount) == 1 {
            budget.charge::<u8>(0).unwrap();
        }
        if bounds.limit(ResourceBound::PassMemory) == 1 {
            budget.charge_payload(1).unwrap();
        }
        assert!(
            probe_seh4_registration(
                &image,
                &bytes,
                &IcedDecoder,
                VirtualAddress::new(0x0040_1010),
                &mut budget,
            )
            .is_err()
        );
    }
}

#[test]
fn missing_decoder_semantics_and_nonexecutable_helper_bytes_are_not_substituted() {
    let mut bytes = msvc_seh4_helper_image(false);
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let context = context(ResourceBounds::default());
    assert_eq!(
        probe_seh4_registration(
            &image,
            &bytes,
            &NoSemanticDecoder,
            VirtualAddress::new(0x0040_1010),
            &mut PassBudget::new(&context)
        )
        .unwrap(),
        None
    );
    bytes.resize(0x600, 0);
    bytes.copy_within(0x230..0x275, 0x400);
    bytes[0x86..0x88].copy_from_slice(&2_u16.to_le_bytes());
    bytes[0xd0..0xd4].copy_from_slice(&0x3000_u32.to_le_bytes());
    bytes[0x1a0..0x1c8].fill(0);
    bytes[0x1a0..0x1a8].copy_from_slice(b".rdata\0\0");
    bytes[0x1a8..0x1ac].copy_from_slice(&0x200_u32.to_le_bytes());
    bytes[0x1ac..0x1b0].copy_from_slice(&0x2000_u32.to_le_bytes());
    bytes[0x1b0..0x1b4].copy_from_slice(&0x200_u32.to_le_bytes());
    bytes[0x1b4..0x1b8].copy_from_slice(&0x400_u32.to_le_bytes());
    bytes[0x1c4..0x1c8].copy_from_slice(&0x4000_0040_u32.to_le_bytes());
    bytes[0x218..0x21c].copy_from_slice(&0xfe4_i32.to_le_bytes());
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let target = VirtualAddress::new(0x0040_2000);
    assert!(image.mapped_bytes_at(&bytes, target).is_some());
    assert!(image.executable_bytes_at(&bytes, target).is_none());
    assert_eq!(probe(&bytes).unwrap(), None);
}
