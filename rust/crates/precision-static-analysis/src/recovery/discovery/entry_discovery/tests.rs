use super::EntryDiscovery;
use crate::recovery::{
    discovery::{
        recovered_code::RecoveredCode,
        routines::{RoutineMemory, SwitchData},
    },
    flow_facts::FlowFacts,
};
use precision_decoder_iced_x86::IcedDecoder;
use precision_fixtures::small_image;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::ResourceBounds;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn prior_cumulative_entries_and_memory_are_observed_before_seed_storage() {
    let bytes = small_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let instructions = BTreeMap::new();
    let seeds = BTreeMap::new();
    let (switch_data, import_slots) = (SwitchData::default(), BTreeSet::new());
    let discovery = EntryDiscovery {
        code: RecoveredCode::builder()
            .image(&image)
            .bytes(&bytes)
            .decoder(&IcedDecoder)
            .instructions(&instructions)
            .seeds(&seeds)
            .switch_data(&switch_data)
            .import_slots(&import_slots)
            .flow_facts(FlowFacts::default())
            .build(),
    };
    for memory in [false, true] {
        let bounds = if memory {
            ResourceBounds::builder().pass_memory_bytes(16).build()
        } else {
            ResourceBounds::builder().entry_count(1).build()
        };
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let mut budget = PassBudget::new(&context);
        if memory {
            budget.charge_payload(16).unwrap();
        } else {
            budget.charge::<u8>(0).unwrap();
        }
        assert!(matches!(
            discovery.collect(
                &mut RoutineMemory::new(
                    &image,
                    &bytes,
                    precision_resource_bounds::constants::DEFAULT_FUNCTION_SEARCH_STEPS
                ),
                &mut budget
            ),
            Err(PassStop::Bound(_))
        ));
    }
}

#[test]
fn a_spent_original_deadline_is_not_restarted_by_entry_discovery() {
    let bytes = small_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let instructions = BTreeMap::new();
    let seeds = BTreeMap::new();
    let context = precision_fixtures::checked_pass_context(
        &ResourceBounds::builder().pass_time_budget_ms(0).build(),
        PassBudget::resource_declarations(),
    );
    let (switch_data, import_slots) = (SwitchData::default(), BTreeSet::new());
    let discovery = EntryDiscovery {
        code: RecoveredCode::builder()
            .image(&image)
            .bytes(&bytes)
            .decoder(&IcedDecoder)
            .instructions(&instructions)
            .seeds(&seeds)
            .switch_data(&switch_data)
            .import_slots(&import_slots)
            .flow_facts(FlowFacts::default())
            .build(),
    };
    assert!(matches!(
        discovery.collect(
            &mut RoutineMemory::new(
                &image,
                &bytes,
                precision_resource_bounds::constants::DEFAULT_FUNCTION_SEARCH_STEPS
            ),
            &mut PassBudget::new(&context)
        ),
        Err(PassStop::DeadlineReached)
    ));
}
