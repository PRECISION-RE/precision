use precision_binary_model::{StageAddress, VirtualAddress};
use precision_claims::Resolution;
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};
use std::collections::BTreeSet;

/// Resolved return facts for mapped file bytes of this exact analyzed input.
pub(super) fn non_returning_functions(
    resolution: &Resolution,
    image: &LoadedImage,
    budget: &mut PassBudget<'_>,
) -> Result<BTreeSet<VirtualAddress>, PassStop> {
    let mut known = BTreeSet::new();
    budget.checkpoint()?;
    for fact in resolution.facts() {
        budget.checkpoint()?;
        if !fact.value().proves_no_return()
            || fact.fact().element().input() != Some(image.identity())
        {
            continue;
        }
        let Some(StageAddress::FileImage(offset)) = fact.fact().element().address() else {
            continue;
        };
        let Ok(address) = image.mapping().file_offset_to_runtime_address(offset) else {
            continue;
        };
        if !known.contains(&address) {
            budget.charge::<VirtualAddress>(0)?;
            known.insert(address);
        }
    }
    Ok(known)
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_attribution::TrackingLevel;
    use precision_binary_model::FileOffset;
    use precision_claims::{
        Claim, ClaimContent, Element, EvidenceClass, FactValue, Policy, Producer, ProducerName,
        ProducerVersion, ReturnBehavior, SourceClass, resolve,
    };
    use precision_loader::Loader;
    use precision_loader_object::ObjectLoader;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    fn return_fixture(behavior: ReturnBehavior) -> (LoadedImage, Resolution) {
        let bytes = precision_fixtures::import_thunk_image();
        let image = ObjectLoader
            .load(&bytes, &ResourceBounds::default())
            .unwrap();
        let claims: Vec<_> = [0x210, 0x218]
            .into_iter()
            .map(|offset| {
                Claim::new(
                    ClaimContent::builder()
                        .bounds(&precision_resource_bounds::ResourceBounds::default())
                        .element(Element::new(
                            image.identity(),
                            StageAddress::FileImage(FileOffset::new(offset)),
                        ))
                        .value(FactValue::NoReturn { behavior })
                        .source(SourceClass::HumanDecision)
                        .producer(
                            Producer::builder()
                                .name(ProducerName::new("return-fact-admission").unwrap())
                                .version(ProducerVersion::new("1").unwrap())
                                .build(),
                        )
                        .attribution(
                            TrackingLevel::Complete
                                .project(&precision_fixtures::human("test", "alice")),
                        )
                        .evidence(EvidenceClass::Exact)
                        .build()
                        .unwrap(),
                )
            })
            .collect();
        let resolution = resolve(&claims, &Policy::default(), &[image.identity()]);
        (image, resolution)
    }

    #[test]
    fn mapped_return_facts_obey_entry_and_memory_admission_before_insertion() {
        let (image, resolution) = return_fixture(ReturnBehavior::DoesNotReturn);
        let item_bytes =
            (size_of::<VirtualAddress>() + precision_pass_host::COLLECTION_OVERHEAD_BYTES) as u64;
        let bounds = ResourceBounds::builder()
            .entry_count(2)
            .pass_memory_bytes(2 * item_bytes)
            .build();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        assert_eq!(
            non_returning_functions(&resolution, &image, &mut PassBudget::new(&context)).unwrap(),
            BTreeSet::from([
                VirtualAddress::new(0x0040_1010),
                VirtualAddress::new(0x0040_1018)
            ])
        );
        for (bounds, bound, limit, attempted) in [
            (
                ResourceBounds::builder().entry_count(1).build(),
                ResourceBound::EntryCount,
                1,
                2,
            ),
            (
                ResourceBounds::builder()
                    .pass_memory_bytes(2 * item_bytes - 1)
                    .build(),
                ResourceBound::PassMemory,
                2 * item_bytes - 1,
                2 * item_bytes,
            ),
        ] {
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            assert!(
                matches!(non_returning_functions(&resolution, &image, &mut PassBudget::new(&context)),
                Err(PassStop::Bound(ResourceBoundError::LimitReached {
                    bound: actual_bound, limit: actual_limit, attempted: actual_attempted,
                })) if actual_bound == bound && actual_limit == limit && actual_attempted == attempted)
            );
        }
    }

    #[test]
    fn mapped_return_facts_debit_the_original_shared_scope_before_insertion() {
        let (image, resolution) = return_fixture(ReturnBehavior::DoesNotReturn);
        for bound in [ResourceBound::EntryCount, ResourceBound::PassMemory] {
            let mut bounds = ResourceBounds::default();
            bounds.set_limit(bound, 1);
            let context = precision_fixtures::checked_pass_context(
                &bounds,
                PassBudget::resource_declarations(),
            );
            let mut caller = PassBudget::new(&context);
            if bound == ResourceBound::EntryCount {
                caller.charge_entries(1).unwrap();
            } else {
                caller.charge_payload(1).unwrap();
            }
            let mut nested = PassBudget::new(&context);
            assert!(
                matches!(non_returning_functions(&resolution, &image, &mut nested),
                Err(PassStop::Bound(ResourceBoundError::LimitReached { bound: actual, .. }))
                    if actual == bound)
            );
            assert!(context.resources().validate_publication().is_err());
        }
    }

    #[test]
    fn irrelevant_return_facts_still_observe_the_original_deadline() {
        use precision_pass_host::{Deadline, PassContext};
        use precision_resource_bounds::{BoundRole, ResourceRunOwner};
        let (image, resolution) = return_fixture(ReturnBehavior::Returns);
        let bounds = ResourceBounds::builder().pass_time_budget_ms(2).build();
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_with(
                std::sync::Arc::new(precision_clock::SteppingClock::new(
                    std::time::Duration::from_millis(1),
                )),
                bounds.pass_time_budget(),
            ))
            .build();
        assert!(matches!(
            non_returning_functions(&resolution, &image, &mut PassBudget::new(&context)),
            Err(PassStop::DeadlineReached)
        ));
        assert!(owner.validate_publication().is_err());
    }
}
