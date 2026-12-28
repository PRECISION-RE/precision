//! Explicit SEH4 scope traversal and cumulative bounds over synthetic PE32 bytes.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "synthetic scope records and assertions"
)]

use precision_binary_model::VirtualAddress;
use precision_fixtures::import_thunk_image;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_msvc::{
    MsvcMetadata, MsvcMetadataError, Seh4CookieOffsets, Seh4ScopeRequest, SehRecoveryError,
    SehScopeError,
};
use precision_msvc_pelite::{PeliteMsvcMetadata, recover_seh4_scope_table};
use precision_pass_host::{PassBudget, PassContext, PassStop};
use precision_resource_bounds::ResourceBounds;

fn scope_image() -> Vec<u8> {
    let mut bytes = import_thunk_image();
    let words = [
        (-2_i32).cast_unsigned(),
        0,
        (-72_i32).cast_unsigned(),
        0,
        (-2_i32).cast_unsigned(),
        0x0040_1040,
        0x0040_1060,
        0,
        0,
        u32::MAX,
        u32::MAX,
        0xcccc_cccc,
        0xcccc_cccc,
        1,
        0x0040_1080,
        0,
    ];
    for (index, word) in words.into_iter().enumerate() {
        let offset = 0x3a0 + index * size_of::<u32>();
        bytes[offset..offset + size_of::<u32>()].copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, PeliteMsvcMetadata.resource_declarations())
}

#[test]
fn plain_and_attested_providers_retain_scope_fields_mapping_causes_and_prior_bounds() {
    let bytes = scope_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let context = context(ResourceBounds::default());
    let request = Seh4ScopeRequest::builder()
        .descriptor(VirtualAddress::new(0x0040_11a0))
        .observed_states(&[3, 1])
        .build();
    let expected =
        recover_seh4_scope_table(&image, &bytes, &request, &mut PassBudget::new(&context)).unwrap();
    let attested = PeliteMsvcMetadata::attested(
        precision_reproducibility::ArtifactIdentity::new("complete-seh-provider-test-composition")
            .unwrap(),
    )
    .unwrap();
    for provider in [&PeliteMsvcMetadata as &dyn MsvcMetadata, &attested] {
        assert_eq!(
            provider
                .recover_seh4(&image, &bytes, &request, &mut PassBudget::new(&context))
                .unwrap(),
            Some(expected.clone())
        );
        let unmapped = Seh4ScopeRequest::builder()
            .descriptor(VirtualAddress::new(u64::MAX))
            .observed_states(&[])
            .build();
        assert!(matches!(
            provider.recover_seh4(&image, &bytes, &unmapped, &mut PassBudget::new(&context)),
            Err(SehRecoveryError::Metadata(SehScopeError::Mapping(_)))
        ));
        let bounds = ResourceBounds::builder().entry_count(1).build();
        let limited =
            precision_fixtures::checked_pass_context(&bounds, provider.resource_declarations());
        let mut budget = PassBudget::new(&limited);
        budget.charge::<u8>(0).unwrap();
        assert!(matches!(
            provider.recover_seh4(&image, &bytes, &request, &mut budget),
            Err(SehRecoveryError::Stop(_))
        ));
    }
}

#[test]
fn observed_states_recover_sparse_ancestry_and_exact_cookie_and_pointer_fields() {
    let bytes = scope_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let context = context(ResourceBounds::default());
    let request = Seh4ScopeRequest::builder()
        .descriptor(VirtualAddress::new(0x0040_11a0))
        .observed_states(&[3, 3, 1])
        .build();
    let recovered =
        recover_seh4_scope_table(&image, &bytes, &request, &mut PassBudget::new(&context)).unwrap();
    assert_eq!(recovered.descriptor, request.descriptor);
    assert_eq!(
        recovered.cookies,
        Seh4CookieOffsets::builder()
            .gs_cookie(-2)
            .gs_cookie_xor(0)
            .eh_cookie(-72)
            .eh_cookie_xor(0)
            .build()
    );
    assert_eq!(recovered.observed_states, [1, 3]);
    assert_eq!(
        recovered
            .records
            .iter()
            .map(|record| record.index)
            .collect::<Vec<_>>(),
        [0, 1, 3]
    );
    assert_eq!(recovered.records[0].enclosing_level, -2);
    assert_eq!(
        recovered.records[0].filter,
        Some(VirtualAddress::new(0x0040_1040))
    );
    assert_eq!(
        recovered.records[0].handler,
        Some(VirtualAddress::new(0x0040_1060))
    );
    assert_eq!(recovered.records[1].filter, None);
    assert_eq!(
        recovered.records[1].handler,
        Some(VirtualAddress::new(u64::from(u32::MAX)))
    );
    assert_eq!(recovered.records[2].handler, None);
    let serialized = serde_json::to_vec(&recovered).unwrap();
    assert_eq!(
        serde_json::from_slice::<precision_msvc::Seh4ScopeTable>(&serialized).unwrap(),
        recovered
    );
}

#[test]
fn header_only_observation_does_not_invent_scope_records_or_a_total_length() {
    let bytes = scope_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let context = context(ResourceBounds::default());
    let request = Seh4ScopeRequest::builder()
        .descriptor(VirtualAddress::new(0x0040_11a0))
        .observed_states(&[])
        .build();
    let recovered =
        recover_seh4_scope_table(&image, &bytes, &request, &mut PassBudget::new(&context)).unwrap();
    assert_eq!(
        recovered.records,
        Vec::<precision_msvc::SehScopeRecord>::new()
    );
    assert_eq!(recovered.observed_states, Vec::<u32>::new());
}

#[test]
fn invalid_negative_forward_and_cyclic_levels_have_distinct_structured_causes() {
    for (level, negative) in [(-1_i32, true), (-3, true), (0, false), (1, false)] {
        let mut bytes = scope_image();
        bytes[0x3b0..0x3b4].copy_from_slice(&level.to_le_bytes());
        let image = ObjectLoader
            .load(&bytes, &ResourceBounds::default())
            .unwrap();
        let context = context(ResourceBounds::default());
        let request = Seh4ScopeRequest::builder()
            .descriptor(VirtualAddress::new(0x0040_11a0))
            .observed_states(&[0])
            .build();
        let refusal =
            recover_seh4_scope_table(&image, &bytes, &request, &mut PassBudget::new(&context))
                .unwrap_err();
        if negative {
            assert!(
                matches!(refusal, SehRecoveryError::Metadata(SehScopeError::InvalidEnclosingLevel { descriptor, index: 0, level: actual }) if descriptor == request.descriptor && actual == level)
            );
        } else {
            assert!(
                matches!(refusal, SehRecoveryError::Metadata(SehScopeError::EnclosingOrder { descriptor, index: 0, enclosing }) if descriptor == request.descriptor && enclosing == level.cast_unsigned())
            );
        }
    }
}

#[test]
fn mapping_refusals_keep_the_original_reader_as_a_walkable_source() {
    use std::error::Error;
    let bytes = scope_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let context = context(ResourceBounds::default());
    for (address, states, expected_bytes) in
        [(0x0040_11f8, &[][..], 16), (0x0040_11a0, &[6][..], 12)]
    {
        let request = Seh4ScopeRequest::builder()
            .descriptor(VirtualAddress::new(address))
            .observed_states(states)
            .build();
        let refusal =
            recover_seh4_scope_table(&image, &bytes, &request, &mut PassBudget::new(&context))
                .unwrap_err();
        let original = refusal
            .source()
            .unwrap()
            .source()
            .unwrap()
            .downcast_ref::<precision_msvc::MsvcMetadataError>()
            .unwrap();
        assert!(
            matches!(original, precision_msvc::MsvcMetadataError::Unmapped { bytes, .. } if *bytes == expected_bytes)
        );
    }
}

#[test]
fn a_machine_other_than_i386_is_refused_with_its_number() {
    let mut bytes = scope_image();
    bytes[0x84..0x86].copy_from_slice(&0x8664_u16.to_le_bytes());
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let request = Seh4ScopeRequest::builder()
        .descriptor(VirtualAddress::new(0x0040_11a0))
        .observed_states(&[3])
        .build();
    let context = context(ResourceBounds::default());
    assert!(matches!(
        recover_seh4_scope_table(&image, &bytes, &request, &mut PassBudget::new(&context)),
        Err(SehRecoveryError::Metadata(
            SehScopeError::UnsupportedMachine { machine: 0x8664 }
        ))
    ));
}

#[test]
fn an_oversized_declared_scope_table_is_refused_as_its_own_cause() {
    let bytes = scope_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let request = Seh4ScopeRequest::builder()
        .descriptor(VirtualAddress::new(0x0040_11a0))
        .observed_states(&[3])
        .build();
    for maximum in [0, 15, 63] {
        let bounds = ResourceBounds::builder()
            .declared_structure_size_bytes(maximum)
            .build();
        let context = context(bounds);
        let Err(SehRecoveryError::Metadata(SehScopeError::Mapping(
            MsvcMetadataError::DeclaredStructureSize {
                address,
                limit_bytes,
                attempted_bytes,
            },
        ))) = recover_seh4_scope_table(&image, &bytes, &request, &mut PassBudget::new(&context))
        else {
            panic!("per-table declared-structure refusal required")
        };
        assert_eq!(address, VirtualAddress::new(0x0040_11a0));
        assert_eq!(limit_bytes, maximum);
        assert!(attempted_bytes > maximum);
    }
}

#[test]
fn whole_run_memory_cardinality_and_deadline_bounds_stop_the_scope_walk() {
    let bytes = scope_image();
    let image = ObjectLoader
        .load(&bytes, &ResourceBounds::default())
        .unwrap();
    let request = Seh4ScopeRequest::builder()
        .descriptor(VirtualAddress::new(0x0040_11a0))
        .observed_states(&[3])
        .build();
    for (memory, bounds) in [
        (true, ResourceBounds::builder().pass_memory_bytes(1).build()),
        (false, ResourceBounds::builder().entry_count(1).build()),
    ] {
        let context = context(bounds);
        let mut budget = PassBudget::new(&context);
        if memory {
            budget.charge_payload(1).unwrap();
        } else {
            budget.charge::<u8>(0).unwrap();
        }
        assert!(matches!(
            recover_seh4_scope_table(&image, &bytes, &request, &mut budget),
            Err(SehRecoveryError::Stop(PassStop::Bound(_)))
        ));
    }
    let expired = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
    assert!(matches!(
        recover_seh4_scope_table(&image, &bytes, &request, &mut PassBudget::new(&expired)),
        Err(SehRecoveryError::Stop(PassStop::DeadlineReached))
    ));
}
