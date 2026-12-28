//! Typed SEH4 frame-prefix hypotheses without handler or scope identity claims.

use precision_binary_model::VirtualAddress;
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc::{Seh4Registration, probe_seh4_registration};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::{ResourceBound, ResourceBounds};

fn prefix() -> Vec<u8> {
    vec![
        0x55, 0x8b, 0xec, 0x6a, 0xfe, 0x68, 0xa0, 0x11, 0x40, 0, 0x68, 0x60, 0x10, 0x40, 0, 0x90,
        0x8d, 0x45, 0xf0, 0x64, 0xa3, 0, 0, 0, 0,
    ]
}

fn image_bytes(prefix: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = precision_fixtures::import_thunk_image();
    bytes.get_mut(0x200..0x260)?.fill(0xcc);
    bytes
        .get_mut(0x200..0x200 + prefix.len())?
        .copy_from_slice(prefix);
    Some(bytes)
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
        VirtualAddress::new(0x0040_1000),
        &mut PassBudget::new(&context(bounds)),
    )?)
}

#[test]
fn frame_values_and_derived_try_level_offset_preserve_original_instructions() {
    let bytes = image_bytes(&prefix()).unwrap();
    let expected = Seh4Registration::builder()
        .entry(VirtualAddress::new(0x0040_1000))
        .descriptor(VirtualAddress::new(0x0040_11a0))
        .handler(VirtualAddress::new(0x0040_1060))
        .instruction(VirtualAddress::new(0x0040_1013))
        .try_level_displacement(-4)
        .build();
    assert_eq!(probe(&bytes).unwrap(), Some(expected));
    let encoded = serde_json::to_vec(&expected).unwrap();
    assert_eq!(
        serde_json::from_slice::<Seh4Registration>(&encoded).unwrap(),
        expected
    );
    let mut shifted = prefix();
    *shifted.get_mut(18).unwrap() = 0xe0;
    assert_eq!(
        probe(&image_bytes(&shifted).unwrap())
            .unwrap()
            .unwrap()
            .try_level_displacement,
        -20
    );
    let mut full_width = prefix();
    full_width.splice(3..5, [0x68, 0xfe, 0xff, 0xff, 0xff]);
    assert_eq!(
        probe(&image_bytes(&full_width).unwrap())
            .unwrap()
            .unwrap()
            .descriptor,
        expected.descriptor
    );
    let mut hotpatch = prefix();
    hotpatch.splice(..0, [0x8b, 0xff]);
    assert_eq!(
        probe(&image_bytes(&hotpatch).unwrap())
            .unwrap()
            .unwrap()
            .try_level_displacement,
        -4
    );
    let mut values = prefix();
    values
        .get_mut(6..10)
        .unwrap()
        .copy_from_slice(&u32::MAX.to_le_bytes());
    values.get_mut(11..15).unwrap().fill(0);
    let retained = probe(&image_bytes(&values).unwrap()).unwrap().unwrap();
    assert_eq!(
        retained.descriptor,
        VirtualAddress::new(u64::from(u32::MAX))
    );
    assert_eq!(retained.handler, VirtualAddress::new(0));
}

#[test]
fn incomplete_or_different_frame_semantics_supply_no_registration() {
    for (offset, replacement) in [
        (4, 0xff),  // SEH3-shaped initial level.
        (5, 0x90),  // Scope push absent.
        (10, 0x90), // Handler push absent.
        (15, 0xc3), // Prefix terminated before registration.
        (16, 0x8b), // Loaded value rather than effective address.
        (17, 0x44), // Indexed effective address.
        (19, 0x65), // GS register store.
        (21, 1),    // Different segment offset.
    ] {
        let mut encoded = prefix();
        *encoded.get_mut(offset).unwrap() = replacement;
        assert_eq!(
            probe(&image_bytes(&encoded).unwrap()).unwrap(),
            None,
            "{encoded:02x?}"
        );
    }
    let mut clobbered = prefix();
    clobbered.insert(19, 0x90);
    assert_eq!(probe(&image_bytes(&clobbered).unwrap()).unwrap(), None);
    let mut other_register = prefix();
    *other_register.get_mut(17).unwrap() = 0x4d;
    assert_eq!(probe(&image_bytes(&other_register).unwrap()).unwrap(), None);
    let mut subword_store = prefix();
    subword_store.insert(19, 0x66);
    assert_eq!(probe(&image_bytes(&subword_store).unwrap()).unwrap(), None);
    let mut subword_push = prefix();
    subword_push.insert(3, 0x66);
    assert_eq!(probe(&image_bytes(&subword_push).unwrap()).unwrap(), None);
}

#[test]
fn original_bounds_and_deadline_are_observed_without_a_new_ledger() {
    let bytes = image_bytes(&prefix()).unwrap();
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
                VirtualAddress::new(0x0040_1000),
                &mut budget
            )
            .is_err()
        );
    }
}

#[test]
#[ignore = "requires the pinned generated MSVC Windows corpus"]
fn original_crt_frame_supplies_scope_handler_registration_and_try_level_location() {
    let root = std::env::var_os(GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE).unwrap();
    let bytes = std::fs::read(
        std::path::PathBuf::from(root).join("generated/msvc-14.50.35717-x86/flow_debug.exe"),
    )
    .unwrap();
    let bounds = ResourceBounds::default();
    let image = ObjectLoader.load(&bytes, &bounds).unwrap();
    assert_eq!(
        image.identity().to_string(),
        "d1e901dbb7312f758e92d0faa47d25b7ddd0bcce57dc1425bfea89126f53552e"
    );
    let frame = probe_seh4_registration(
        &image,
        &bytes,
        &IcedDecoder,
        VirtualAddress::new(0x0040_1c80),
        &mut PassBudget::new(&context(bounds)),
    )
    .unwrap()
    .unwrap();
    assert_eq!(frame.entry, VirtualAddress::new(0x0040_1c80));
    assert_eq!(frame.descriptor, VirtualAddress::new(0x0040_37a8));
    assert_eq!(frame.handler, VirtualAddress::new(0x0040_23b0));
    assert_eq!(frame.try_level_displacement, -4);
    let instruction = image
        .executable_bytes_at(&bytes, frame.instruction)
        .unwrap();
    assert_eq!(instruction.get(..6).unwrap(), [0x64, 0xa3, 0, 0, 0, 0]);
}

#[test]
#[ignore = "requires the pinned generated MSVC Windows corpus"]
fn original_crt_helper_caller_supplies_scope_handler_and_call_provenance() {
    let root = std::env::var_os(GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE).unwrap();
    let bytes = std::fs::read(
        std::path::PathBuf::from(root).join("generated/msvc-14.50.35717-x86/flow_ltcg.exe"),
    )
    .unwrap();
    let bounds = ResourceBounds::default();
    let image = ObjectLoader.load(&bytes, &bounds).unwrap();
    assert_eq!(
        image.identity().to_string(),
        "5ed9848e5c4ba73c1bcb502e70a15468cad7dbc62fad58f63c1247085cd92d17"
    );
    let frame = probe_seh4_registration(
        &image,
        &bytes,
        &IcedDecoder,
        VirtualAddress::new(0x0040_1439),
        &mut PassBudget::new(&context(bounds)),
    )
    .unwrap()
    .expect("complete original SEH4 helper caller must supply registration evidence");
    assert_eq!(frame.entry, VirtualAddress::new(0x0040_1439));
    assert_eq!(frame.descriptor, VirtualAddress::new(0x0040_2690));
    assert_eq!(frame.handler, VirtualAddress::new(0x0040_1a85));
    assert_eq!(frame.instruction, VirtualAddress::new(0x0040_1440));
    assert_eq!(frame.try_level_displacement, -4);
    let helper = frame.helper.unwrap();
    assert_eq!(helper.entry, VirtualAddress::new(0x0040_1a40));
    assert_eq!(
        helper.registration_instruction,
        VirtualAddress::new(0x0040_1a7e)
    );
    assert_eq!(helper.stack_allocation_bytes, 20);
    assert!(!helper.stores_gs_cookie);
}
