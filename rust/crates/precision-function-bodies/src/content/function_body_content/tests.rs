use super::*;
use precision_binary_model::{FileOffset, StageRange};
use precision_resource_bounds::ResourceBounds;

#[test]
fn equal_digest_metadata_never_substitutes_for_complete_byte_comparison()
-> Result<(), Box<dyn std::error::Error>> {
    let range = StageRange::new(StageAddress::FileImage(FileOffset::new(10)), 6)?;
    let body = FunctionBody::new(vec![range])?;
    let left_backing = [FunctionBodyBacking::builder()
        .range(range)
        .bytes(b"abcdef")
        .build()];
    let right_backing = [FunctionBodyBacking::builder()
        .range(range)
        .bytes(b"abcdeg")
        .build()];
    let bounds = ResourceBounds::default();
    let context = precision_fixtures::checked_pass_context(
        &bounds,
        FunctionBodyContent::resource_declarations(),
    );
    let mut budget = PassBudget::new(&context);
    let left_input = FunctionBodyContentInput::builder()
        .body(&body)
        .entry(range.start())
        .machine(Machine::I386)
        .mode(BitCount::new(32))
        .backing(&left_backing)
        .build();
    let right_input = FunctionBodyContentInput::builder()
        .body(&body)
        .entry(range.start())
        .machine(Machine::I386)
        .mode(BitCount::new(32))
        .backing(&right_backing)
        .build();
    let left = FunctionBodyContent::parse(&left_input, &mut budget)?;
    let mut right = FunctionBodyContent::parse(&right_input, &mut budget)?;
    right.identity = left.identity;
    assert_eq!(left.identity(), right.identity());
    assert!(!left.exact_eq(&right, &mut budget)?);
    Ok(())
}
