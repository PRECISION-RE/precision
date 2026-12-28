use precision_resource_bounds::ResourceBound;
use strum::{EnumCount, IntoEnumIterator};

/// Fixed membership of the existing resource-bound vocabulary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ResourceMembers(u32);

const _: () = assert!(ResourceBound::COUNT <= u32::BITS as usize);

impl FromIterator<ResourceBound> for ResourceMembers {
    fn from_iter<T: IntoIterator<Item = ResourceBound>>(bounds: T) -> Self {
        bounds
            .into_iter()
            .fold(Self::default(), |mut members, bound| {
                members.insert(bound);
                members
            })
    }
}

impl ResourceMembers {
    pub(crate) fn insert(&mut self, bound: ResourceBound) {
        self.0 |= Self::bit(bound);
    }

    pub(crate) fn contains(self, bound: ResourceBound) -> bool {
        self.0 & Self::bit(bound) != 0
    }

    /// Returns the smallest shared resource in the declared enum order.
    pub(crate) fn first_overlap(self, other: Self) -> Option<ResourceBound> {
        let shared = Self(self.0 & other.0);
        ResourceBound::iter()
            .filter(|bound| shared.contains(*bound))
            .min()
    }

    fn bit(bound: ResourceBound) -> u32 {
        1_u32 << (bound as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DerivedError;
    use crate::DerivedRecipe;
    use crate::derived::recipe::namespace_facts_from_source;
    use crate::derived::storage::stored_row::row_failure;
    use crate::derived::storage::stored_row::with_row;
    use precision_project_format::encode_record;
    use precision_resource_bounds::ResourceBounds;
    use precision_resource_bounds::ScopedMemory;
    use precision_wire_model::project;
    use std::ops::ControlFlow;

    #[test]
    fn multiple_overlaps_keep_enum_minimum_and_the_actual_semantic_namespace() {
        let mut recipe = crate::derived::tests::support::stored_header_with_frozen_inputs(0).recipe;
        recipe.bounds = serde_json::from_value(serde_json::json!({
            ResourceBound::InputSize.name(): "17",
            ResourceBound::EntryCount.name(): "99",
        }))
        .unwrap();
        assert!(ResourceBound::InputSize < ResourceBound::EntryCount);
        assert!(ResourceBound::InputSize.name() > ResourceBound::EntryCount.name());
        let expected = recipe.namespace().unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let bytes = encode_record(&recipe).unwrap();
        let mut observed = None;
        with_row::<DerivedRecipe, DerivedError>(&bytes, &memory, |_, value| {
            let outcome = project(value, &mut |node| {
                observed = Some(namespace_facts_from_source(node, &memory));
                ControlFlow::Continue(())
            })
            .map_err(row_failure)?;
            assert_eq!(outcome, precision_wire_model::Projection::Completed);
            Ok(ControlFlow::Continue(()))
        })
        .unwrap()
        .continue_value()
        .expect("stored recipe projection must complete")
        .unwrap();
        let facts = observed
            .unwrap()
            .unwrap()
            .continue_value()
            .expect("identity facts must complete");
        let mut consumed = ResourceMembers::default();
        consumed.insert(ResourceBound::EntryCount);
        consumed.insert(ResourceBound::InputSize);
        assert_eq!(facts.namespace, expected);
        assert_eq!(
            facts.bounds.first_overlap(consumed),
            Some(ResourceBound::InputSize)
        );
        let mut unrelated = ResourceMembers::default();
        unrelated.insert(ResourceBound::PassMemory);
        assert_eq!(facts.bounds.first_overlap(unrelated), None);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
