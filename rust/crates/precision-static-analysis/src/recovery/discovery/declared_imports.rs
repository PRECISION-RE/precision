use precision_binary_model::VirtualAddress;
use precision_loader::{ImportKind, LoadedImage, Machine};
use precision_pass_host::{PassBudget, PassStop};
use std::collections::BTreeSet;

/// Unique declared pointer slots of the imports named `names`.
///
/// Empty unless the image is I386.
pub(in crate::recovery) fn named_slots(
    image: &LoadedImage,
    names: &[&str],
    budget: &mut PassBudget<'_>,
) -> Result<BTreeSet<VirtualAddress>, PassStop> {
    let mut slots = BTreeSet::new();
    if image.machine() != Machine::I386 {
        return Ok(slots);
    }
    for module in image.imports() {
        budget.checkpoint()?;
        for symbol in module.symbols() {
            budget.checkpoint()?;
            if matches!(symbol.kind(), ImportKind::ByName { name, .. } if names.contains(&name.as_str()))
                && !slots.contains(&symbol.slot())
            {
                budget.charge::<VirtualAddress>(0)?;
                slots.insert(symbol.slot());
            }
        }
    }
    Ok(slots)
}

/// Unique declared pointer slots admitted to the original cumulative ledger.
pub(in crate::recovery) fn collect(
    image: &LoadedImage,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeSet<VirtualAddress>, PassStop> {
    let mut slots = BTreeSet::new();
    for module in image.imports() {
        budget.checkpoint()?;
        for symbol in module.symbols() {
            budget.checkpoint()?;
            if !slots.contains(&symbol.slot()) {
                budget.charge::<VirtualAddress>(0)?;
                slots.insert(symbol.slot());
            }
        }
    }
    Ok(slots)
}

#[cfg(test)]
mod tests {
    use super::collect;
    use precision_binary_model::VirtualAddress;
    use precision_fixtures::import_thunk_image;
    use precision_loader::Loader;
    use precision_loader_object::ObjectLoader;
    use precision_pass_host::{PassBudget, PassStop};
    use precision_resource_bounds::ResourceBounds;
    use std::collections::BTreeSet;

    #[test]
    fn original_slots_are_retained_without_following_their_pointer_contents() {
        let image = ObjectLoader
            .load(&import_thunk_image(), &ResourceBounds::default())
            .unwrap();
        let context = precision_fixtures::checked_pass_context(
            &ResourceBounds::default(),
            PassBudget::resource_declarations(),
        );
        assert_eq!(
            collect(&image, &mut PassBudget::new(&context)).unwrap(),
            BTreeSet::from([
                VirtualAddress::new(0x0040_1150),
                VirtualAddress::new(0x0040_1154)
            ])
        );
        let bounds = ResourceBounds::builder().entry_count(1).build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let mut budget = PassBudget::new(&context);
        budget.charge::<u8>(0).unwrap();
        assert!(matches!(
            collect(&image, &mut budget),
            Err(PassStop::Bound(_))
        ));
    }
}
