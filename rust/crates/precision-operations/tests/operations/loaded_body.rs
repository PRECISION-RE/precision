use precision_binary_model::{
    AddressRange, BitCount, FileOffset, ImageStage, InputIdentity, Machine, MappedSegment,
    StageAddress, StageMapping, StageRange, VirtualAddress,
};
use precision_claims::FunctionBody;
use precision_function_bodies::{
    FunctionBodyBacking, FunctionBodyContent, FunctionBodyContentInput,
};
use precision_loader::LoadedImage;
use precision_operations::{
    LoadedBodyContent, LoadedBodyContentError, LoadedBodyContentInput, LoadedInput,
};
use precision_pass_host::{PassBudget, PassContext};
use precision_reproducibility::{ProviderReproducibility, UncachedReason};
use precision_resource_bounds::ResourceBounds;

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, FunctionBodyContent::resource_declarations())
}

fn address(stage: ImageStage, position: u64) -> StageAddress {
    match stage {
        ImageStage::FileImage => StageAddress::FileImage(FileOffset::new(position)),
        ImageStage::RuntimeImage => StageAddress::RuntimeImage(VirtualAddress::new(position)),
    }
}

fn body(
    stage: ImageStage,
    ranges: &[(u64, u64)],
) -> Result<FunctionBody, Box<dyn std::error::Error>> {
    let ranges = ranges
        .iter()
        .map(|(start, length)| StageRange::new(address(stage, *start), *length))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(FunctionBody::new(ranges)?)
}

fn segment(
    file: u64,
    runtime: u64,
    length: u64,
) -> Result<MappedSegment, Box<dyn std::error::Error>> {
    Ok(MappedSegment::builder()
        .file(
            AddressRange::builder()
                .start(FileOffset::new(file))
                .length(length)
                .build()?,
        )
        .runtime(
            AddressRange::builder()
                .start(VirtualAddress::new(runtime))
                .length(length)
                .build()?,
        )
        .build()?)
}

fn loaded(
    bytes: &[u8],
    mapping: Vec<MappedSegment>,
) -> Result<LoadedInput, Box<dyn std::error::Error>> {
    Ok(LoadedInput::builder()
        .image(
            LoadedImage::builder()
                .identity(InputIdentity::of_content(bytes))
                .machine(Machine::I386)
                .image_base(VirtualAddress::new(0))
                .sections(Vec::new())
                .mapping(StageMapping::new(mapping)?)
                .imports(Vec::new())
                .relocations(Vec::new())
                .build(),
        )
        .bytes(bytes.to_vec())
        .load_origin(ProviderReproducibility::Uncached(
            UncachedReason::MutableConfiguration,
        ))
        .build())
}

fn request<'loaded, 'body>(
    loaded: &'loaded LoadedInput,
    body: &'body FunctionBody,
    entry: u64,
) -> LoadedBodyContentInput<'loaded, 'body> {
    LoadedBodyContentInput::builder()
        .loaded(loaded)
        .body(body)
        .entry(address(body.stage(), entry))
        .mode(BitCount::new(32))
        .build()
}

#[test]
fn complete_runtime_ranges_follow_each_actual_segment_and_preserve_original_origin()
-> Result<(), Box<dyn std::error::Error>> {
    let loaded = loaded(
        b"0123456789abcdef",
        vec![
            segment(8, 100, 3)?,
            segment(2, 103, 3)?,
            segment(12, 200, 2)?,
        ],
    )?;
    let body = body(ImageStage::RuntimeImage, &[(100, 6), (200, 2)])?;
    let context = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&context);
    let target = LoadedBodyContent::parse(&request(&loaded, &body, 100), &mut budget)?;
    assert!(std::ptr::eq(target.loaded(), std::ptr::from_ref(&loaded)));
    assert!(std::ptr::eq(target.mapping(), loaded.image().mapping()));
    assert!(std::ptr::eq(target.load_origin(), loaded.load_origin()));
    assert_eq!(
        target.load_origin(),
        &ProviderReproducibility::Uncached(UncachedReason::MutableConfiguration)
    );
    let expected_backing = [
        FunctionBodyBacking::builder()
            .range(StageRange::new(address(ImageStage::RuntimeImage, 100), 6)?)
            .bytes(b"89a234")
            .build(),
        FunctionBodyBacking::builder()
            .range(StageRange::new(address(ImageStage::RuntimeImage, 200), 2)?)
            .bytes(b"cd")
            .build(),
    ];
    let expected_input = FunctionBodyContentInput::builder()
        .body(&body)
        .entry(address(ImageStage::RuntimeImage, 100))
        .machine(Machine::I386)
        .mode(BitCount::new(32))
        .backing(&expected_backing)
        .build();
    let expected = FunctionBodyContent::parse(&expected_input, &mut budget)?;
    assert!(target.content().exact_eq(&expected, &mut budget)?);
    assert_eq!(target.content().backing().len(), 3);
    Ok(())
}

#[test]
fn file_stage_preserves_discontiguous_original_ranges_without_mapping_substitution()
-> Result<(), Box<dyn std::error::Error>> {
    let loaded = loaded(b"0123456789abcdef", vec![segment(8, 100, 3)?])?;
    let body = body(ImageStage::FileImage, &[(2, 3), (8, 3)])?;
    let context = context(ResourceBounds::default());
    let target =
        LoadedBodyContent::parse(&request(&loaded, &body, 2), &mut PassBudget::new(&context))?;
    assert_eq!(target.content().body().stage(), ImageStage::FileImage);
    assert_eq!(target.content().backing()[0].bytes, b"234");
    assert_eq!(target.content().backing()[1].bytes, b"89a");
    assert_eq!(target.content().body().ranges().len(), 2);
    Ok(())
}

#[test]
fn changed_input_outside_requested_body_cannot_inherit_loaded_image_identity()
-> Result<(), Box<dyn std::error::Error>> {
    let original = loaded(b"0123456789abcdef", Vec::new())?;
    let changed = LoadedInput::builder()
        .image(original.image().clone())
        .bytes(b"X123456789abcdef".to_vec())
        .build();
    let body = body(ImageStage::FileImage, &[(8, 3)])?;
    let context = context(ResourceBounds::default());
    assert!(matches!(
        LoadedBodyContent::parse(&request(&changed, &body, 8), &mut PassBudget::new(&context)),
        Err(LoadedBodyContentError::InputIdentity { expected, found })
            if expected == InputIdentity::of_content(b"0123456789abcdef")
                && found == InputIdentity::of_content(b"X123456789abcdef")
    ));
    Ok(())
}

#[test]
fn missing_runtime_gap_and_virtual_tail_are_explicit_unmapped_addresses()
-> Result<(), Box<dyn std::error::Error>> {
    let context = context(ResourceBounds::default());
    for mapping in [
        vec![segment(0, 100, 3)?],
        vec![segment(0, 100, 3)?, segment(3, 104, 3)?],
    ] {
        let loaded = loaded(b"012345", mapping)?;
        let body = body(ImageStage::RuntimeImage, &[(100, 6)])?;
        assert!(matches!(
            LoadedBodyContent::parse(&request(&loaded, &body, 100), &mut PassBudget::new(&context)),
            Err(LoadedBodyContentError::Unmapped { address: StageAddress::RuntimeImage(address) }) if address.get() == 103
        ));
    }
    Ok(())
}

#[test]
fn declared_mapping_and_file_ranges_require_complete_actual_input_backing()
-> Result<(), Box<dyn std::error::Error>> {
    let loaded = loaded(b"0123", vec![segment(2, 100, 4)?])?;
    let context = context(ResourceBounds::default());
    for (stage, start) in [(ImageStage::FileImage, 2), (ImageStage::RuntimeImage, 100)] {
        let body = body(stage, &[(start, 4)])?;
        assert!(matches!(
            LoadedBodyContent::parse(&request(&loaded, &body, start), &mut PassBudget::new(&context)),
            Err(LoadedBodyContentError::Truncated { range })
                if range.start() == address(ImageStage::FileImage, 2) && range.length() == 4
        ));
    }
    Ok(())
}

#[test]
fn wrong_entry_stage_cannot_be_relabelled_to_the_body_stage()
-> Result<(), Box<dyn std::error::Error>> {
    let loaded = loaded(b"0123", Vec::new())?;
    let body = body(ImageStage::FileImage, &[(0, 4)])?;
    let context = context(ResourceBounds::default());
    let request = LoadedBodyContentInput::builder()
        .loaded(&loaded)
        .body(&body)
        .entry(address(ImageStage::RuntimeImage, 0))
        .mode(BitCount::new(32))
        .build();
    assert!(matches!(
        LoadedBodyContent::parse(&request, &mut PassBudget::new(&context)),
        Err(LoadedBodyContentError::Geometry(_))
    ));
    Ok(())
}

#[test]
fn full_input_size_and_original_spent_memory_and_deadline_remain_authoritative()
-> Result<(), Box<dyn std::error::Error>> {
    let loaded = loaded(b"0123456789abcdef", Vec::new())?;
    let body = body(ImageStage::FileImage, &[(8, 3)])?;
    let request = request(&loaded, &body, 8);
    let small = context(ResourceBounds::builder().input_size_bytes(3).build());
    assert!(matches!(
        LoadedBodyContent::parse(&request, &mut PassBudget::new(&small)),
        Err(LoadedBodyContentError::Stopped(_))
    ));
    let expired = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
    assert!(matches!(
        LoadedBodyContent::parse(&request, &mut PassBudget::new(&expired)),
        Err(LoadedBodyContentError::Stopped(_))
    ));
    let memory = context(
        ResourceBounds::builder()
            .pass_memory_bytes(1_048_576)
            .build(),
    );
    let mut spent = PassBudget::new(&memory);
    spent.charge_payload(1_048_576)?;
    assert!(matches!(
        LoadedBodyContent::parse(&request, &mut spent),
        Err(LoadedBodyContentError::Stopped(_))
    ));
    Ok(())
}

#[test]
fn actual_pe_loader_mapping_preserves_exact_body_content_across_both_stages()
-> Result<(), Box<dyn std::error::Error>> {
    use precision_fixtures::{SMALL_IMAGE_CODE, SMALL_IMAGE_TEXT_ADDRESS, small_image};
    use precision_loader::Loader;
    use precision_loader_object::ObjectLoader;

    let bytes = small_image();
    let mut declarations = FunctionBodyContent::resource_declarations();
    declarations.extend(&ObjectLoader.resource_declarations());
    let context =
        precision_fixtures::checked_pass_context(&ResourceBounds::default(), declarations);
    let origin = ObjectLoader.reproducibility();
    let image = ObjectLoader.load_in_context(&bytes, &context)?;
    let runtime_address = VirtualAddress::new(SMALL_IMAGE_TEXT_ADDRESS);
    let file_address = image
        .mapping()
        .runtime_address_to_file_offset(runtime_address)?;
    let loaded = LoadedInput::builder()
        .image(image)
        .bytes(bytes)
        .load_origin(origin)
        .load_declarations(ObjectLoader.resource_declarations())
        .build();
    let runtime = body(
        ImageStage::RuntimeImage,
        &[(runtime_address.get(), SMALL_IMAGE_CODE.len() as u64)],
    )?;
    let file = body(
        ImageStage::FileImage,
        &[(file_address.get(), SMALL_IMAGE_CODE.len() as u64)],
    )?;
    let mut budget = PassBudget::new(&context);
    let runtime_content = LoadedBodyContent::parse(
        &request(&loaded, &runtime, runtime_address.get()),
        &mut budget,
    )?;
    let file_content =
        LoadedBodyContent::parse(&request(&loaded, &file, file_address.get()), &mut budget)?;
    assert_eq!(
        runtime_content.content().backing()[0].bytes,
        SMALL_IMAGE_CODE
    );
    assert_eq!(file_content.content().backing()[0].bytes, SMALL_IMAGE_CODE);
    assert!(
        runtime_content
            .content()
            .exact_eq(file_content.content(), &mut budget)?
    );
    assert_eq!(
        runtime_content.content().identity(),
        file_content.content().identity()
    );
    assert!(std::ptr::eq(
        runtime_content.load_origin(),
        loaded.load_origin()
    ));
    Ok(())
}
