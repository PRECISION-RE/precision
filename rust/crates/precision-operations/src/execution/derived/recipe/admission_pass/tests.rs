use super::*;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

fn pass(entries: &[VirtualAddress]) -> RecipeAdmissionPass<'_> {
    RecipeAdmissionPass::builder()
        .identity(PassIdentity::built_in(crate::constants::NATIVE_RECIPE_PASS_NAME).unwrap())
        .additional_entries(entries)
        .build()
}

#[test]
fn original_entries_are_copied_whole_at_exact_and_lifted_limits() {
    for count in [0_usize, 1, 257] {
        let entries: Vec<_> = (0..count)
            .map(|index| VirtualAddress::new((index % 2) as u64))
            .collect();
        let pass = pass(&entries);
        let bounds = ResourceBounds::builder()
            .entry_count(count as u64)
            .pass_memory_bytes(size_of_val(entries.as_slice()) as u64)
            .build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
        assert_eq!(
            pass.run(&context).unwrap(),
            std::ops::ControlFlow::Continue(entries)
        );
        context.resources().validate_publication().unwrap();
    }
}

#[test]
fn caller_memory_is_debited_before_recipe_copying() {
    let entries = [VirtualAddress::new(9), VirtualAddress::new(3)];
    let pass = pass(&entries);
    let payload = size_of_val(entries.as_slice());
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(payload as u64)
        .build();
    let context = precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
    PassBudget::new(&context).charge_payload(1).unwrap();
    assert!(matches!(
        pass.run(&context),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit,
            attempted,
        })) if limit == payload as u64 && attempted == payload as u64 + 1
    ));
    assert!(context.resources().validate_publication().is_err());
    assert!(pass.run(&context).is_err());
    assert_eq!(entries, [VirtualAddress::new(9), VirtualAddress::new(3)]);
}

#[test]
fn caller_entries_are_debited_before_recipe_copying() {
    let entries = [VirtualAddress::new(9), VirtualAddress::new(3)];
    let pass = pass(&entries);
    let bounds = ResourceBounds::builder().entry_count(3).build();
    let context = precision_fixtures::checked_pass_context(&bounds, pass.resource_declarations());
    PassBudget::new(&context).charge_entries(2).unwrap();
    assert!(matches!(
        pass.run(&context),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::EntryCount,
            limit: 3,
            attempted: 4,
        }))
    ));
    assert!(context.resources().validate_publication().is_err());
}
