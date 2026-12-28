//! Complete backing, exact relative geometry and original cumulative admission.

use precision_binary_model::{
    BitCount, FileOffset, ImageStage, Machine, StageAddress, StageRange, VirtualAddress,
};
use precision_claims::FunctionBody;
use precision_function_bodies::{
    FunctionBodyBacking, FunctionBodyContent, FunctionBodyContentError, FunctionBodyContentInput,
};
use precision_pass_host::{PassBudget, PassContext};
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

fn piece(
    stage: ImageStage,
    start: u64,
    bytes: &[u8],
) -> Result<FunctionBodyBacking<'_>, Box<dyn std::error::Error>> {
    Ok(FunctionBodyBacking::builder()
        .range(StageRange::new(address(stage, start), bytes.len() as u64)?)
        .bytes(bytes)
        .build())
}

fn content<'body, 'data>(
    body: &'body FunctionBody,
    entry: u64,
    backing: &[FunctionBodyBacking<'data>],
    mode: BitCount,
    budget: &mut PassBudget<'_>,
) -> Result<FunctionBodyContent<'body, 'data>, FunctionBodyContentError> {
    let input = FunctionBodyContentInput::builder()
        .body(body)
        .entry(address(body.stage(), entry))
        .machine(Machine::I386)
        .mode(mode)
        .backing(backing)
        .build();
    FunctionBodyContent::parse(&input, budget)
}

#[test]
fn equivalent_fragmentation_overlap_order_and_absolute_placement_preserve_exact_content()
-> Result<(), Box<dyn std::error::Error>> {
    let file = body(ImageStage::FileImage, &[(100, 6)])?;
    let runtime = body(ImageStage::RuntimeImage, &[(0x4000, 6)])?;
    let fragments = [
        piece(ImageStage::FileImage, 102, b"cdef")?,
        piece(ImageStage::FileImage, 100, b"abcd")?,
        piece(ImageStage::FileImage, 100, b"ab")?,
        piece(ImageStage::FileImage, 104, b"ef")?,
    ];
    let complete = [piece(ImageStage::RuntimeImage, 0x4000, b"abcdef")?];
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let left = content(&file, 100, &fragments, BitCount::new(32), &mut budget)?;
    let right = content(&runtime, 0x4000, &complete, BitCount::new(32), &mut budget)?;
    assert_eq!(left.identity(), right.identity());
    assert!(left.exact_eq(&right, &mut budget)?);
    assert_ne!(left.body().stage(), right.body().stage());
    assert_eq!(
        left.backing()
            .iter()
            .flat_map(|piece| piece.bytes.iter())
            .copied()
            .collect::<Vec<_>>(),
        b"abcdef"
    );
    Ok(())
}

#[test]
fn identical_concatenated_bytes_with_different_gaps_entry_or_mode_have_distinct_identities()
-> Result<(), Box<dyn std::error::Error>> {
    let contiguous = body(ImageStage::FileImage, &[(10, 6)])?;
    let gapped = body(ImageStage::FileImage, &[(10, 3), (20, 3)])?;
    let first = [piece(ImageStage::FileImage, 10, b"abcdef")?];
    let second = [
        piece(ImageStage::FileImage, 10, b"abc")?,
        piece(ImageStage::FileImage, 20, b"def")?,
    ];
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let base = content(&contiguous, 10, &first, BitCount::new(32), &mut budget)?;
    let layout = content(&gapped, 10, &second, BitCount::new(32), &mut budget)?;
    let entry = content(&contiguous, 11, &first, BitCount::new(32), &mut budget)?;
    let mode = content(&contiguous, 10, &first, BitCount::new(16), &mut budget)?;
    for other in [&layout, &entry, &mode] {
        assert_ne!(base.identity(), other.identity());
        assert!(!base.exact_eq(other, &mut budget)?);
    }
    Ok(())
}

#[test]
fn contradictory_overlap_wrong_stage_lengths_and_coverage_have_distinct_causes()
-> Result<(), Box<dyn std::error::Error>> {
    let geometry = body(ImageStage::FileImage, &[(10, 6)])?;
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let conflict = [
        piece(ImageStage::FileImage, 10, b"abcdef")?,
        piece(ImageStage::FileImage, 12, b"XY")?,
    ];
    assert!(matches!(
        content(&geometry, 10, &conflict, BitCount::new(32), &mut budget),
        Err(FunctionBodyContentError::Conflict { .. })
    ));
    let stage = [piece(ImageStage::RuntimeImage, 10, b"abcdef")?];
    assert!(matches!(
        content(&geometry, 10, &stage, BitCount::new(32), &mut budget),
        Err(FunctionBodyContentError::Stage { .. })
    ));
    let length = [FunctionBodyBacking::builder()
        .range(StageRange::new(address(ImageStage::FileImage, 10), 6)?)
        .bytes(b"abc")
        .build()];
    assert!(matches!(
        content(&geometry, 10, &length, BitCount::new(32), &mut budget),
        Err(FunctionBodyContentError::Length { .. })
    ));
    for pieces in [
        vec![piece(ImageStage::FileImage, 10, b"abc")?],
        vec![piece(ImageStage::FileImage, 9, b"xabcdef")?],
        Vec::new(),
    ] {
        assert!(matches!(
            content(&geometry, 10, &pieces, BitCount::new(32), &mut budget),
            Err(FunctionBodyContentError::Coverage)
        ));
    }
    Ok(())
}

#[test]
fn changed_bytes_and_entry_in_a_gap_cannot_be_equal_or_admitted()
-> Result<(), Box<dyn std::error::Error>> {
    let geometry = body(ImageStage::FileImage, &[(10, 3), (20, 3)])?;
    let first = [
        piece(ImageStage::FileImage, 10, b"abc")?,
        piece(ImageStage::FileImage, 20, b"def")?,
    ];
    let changed = [
        piece(ImageStage::FileImage, 10, b"abc")?,
        piece(ImageStage::FileImage, 20, b"deg")?,
    ];
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let left = content(&geometry, 10, &first, BitCount::new(32), &mut budget)?;
    let right = content(&geometry, 10, &changed, BitCount::new(32), &mut budget)?;
    assert!(!left.exact_eq(&right, &mut budget)?);
    assert!(matches!(
        content(&geometry, 15, &first, BitCount::new(32), &mut budget),
        Err(FunctionBodyContentError::Geometry(_))
    ));
    Ok(())
}

#[test]
fn original_spent_budget_input_bound_and_comparison_deadline_are_preserved()
-> Result<(), Box<dyn std::error::Error>> {
    let geometry = body(ImageStage::FileImage, &[(10, 6)])?;
    let pieces = [piece(ImageStage::FileImage, 10, b"abcdef")?];
    let small = context(ResourceBounds::builder().input_size_bytes(5).build());
    assert!(matches!(
        content(
            &geometry,
            10,
            &pieces,
            BitCount::new(32),
            &mut PassBudget::new(&small)
        ),
        Err(FunctionBodyContentError::Stopped(_))
    ));
    let limits = context(
        ResourceBounds::builder()
            .pass_memory_bytes(1_048_576)
            .build(),
    );
    let mut spent = PassBudget::new(&limits);
    spent.charge_payload(1_048_576)?;
    assert!(matches!(
        content(&geometry, 10, &pieces, BitCount::new(32), &mut spent),
        Err(FunctionBodyContentError::Stopped(_))
    ));
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let value = content(&geometry, 10, &pieces, BitCount::new(32), &mut budget)?;
    let deadline = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
    assert!(matches!(
        value.exact_eq(&value, &mut PassBudget::new(&deadline)),
        Err(FunctionBodyContentError::Stopped(_))
    ));
    Ok(())
}

#[test]
fn canonical_content_framing_matches_the_independent_sha256_oracle()
-> Result<(), Box<dyn std::error::Error>> {
    let geometry = body(ImageStage::FileImage, &[(10, 6)])?;
    let backing = [piece(ImageStage::FileImage, 10, b"abcdef")?];
    let ctx = context(ResourceBounds::default());
    let value = content(
        &geometry,
        10,
        &backing,
        BitCount::new(32),
        &mut PassBudget::new(&ctx),
    )?;
    assert_eq!(
        value.identity().to_string(),
        "9d06a2229bbd502ad8343961ef5e8001ad8e4e5a68a025ab9585c8813c91fb7b"
    );
    Ok(())
}
