//! Producer role union, exact admission and absorbing publication refusal requirements.

use std::error::Error as _;
use std::thread;

use precision_resource_bounds::{
    BoundDeclarations, BoundRole, IdentityBounds, IntoEnumIterator as _, ItemBoundError,
    ResourceBound, ResourceBoundError, ResourceBounds, ResourceRun, ResourceRunError,
    ResourceRunOwner, RunAttestation,
};

fn run(
    bounds: &ResourceBounds,
    declarations: &[(ResourceBound, BoundRole)],
) -> (ResourceRunOwner, ResourceRun) {
    let owner = ResourceRunOwner::builder()
        .bounds(bounds)
        .declarations(&declarations.iter().copied().collect())
        .build();
    let resources = owner.resources();
    (owner, resources)
}

fn limited(bound: ResourceBound, capacity: u64) -> ResourceBounds {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(bound, capacity);
    bounds
}

#[test]
fn allocation_arithmetic_refusal_keeps_its_exact_cause_and_declared_role() {
    for bound in ResourceBound::iter() {
        for cause in [
            ResourceBoundError::AccountingOverflow {
                bound,
                current: u64::MAX,
                additional: 1,
            },
            ResourceBoundError::MultiplicationOverflow {
                bound,
                multiplicand: u64::MAX,
                multiplier: 2,
                maximum: u64::MAX,
            },
            ResourceBoundError::RepresentationOverflow {
                bound,
                value: u64::MAX,
                maximum: u64::from(u32::MAX),
            },
        ] {
            for role in [BoundRole::Identity, BoundRole::Attestation] {
                let (owner, resources) = run(&ResourceBounds::default(), &[(bound, role)]);
                assert_eq!(
                    resources.resource_refusal(cause),
                    ResourceRunError::Resource(cause)
                );
                resources.check(bound, 0).unwrap();
                match role {
                    BoundRole::Identity => owner.validate_publication().unwrap(),
                    BoundRole::Attestation => {
                        assert_eq!(
                            owner.validate_publication(),
                            Err(ResourceRunError::Resource(cause))
                        );
                        assert_eq!(owner.attestation(), Err(ResourceRunError::Resource(cause)));
                    }
                }
            }
            let (owner, resources) = run(&ResourceBounds::default(), &[]);
            let expected = ResourceRunError::Undeclared { bound };
            assert_eq!(resources.resource_refusal(cause), expected);
            assert_eq!(owner.validate_publication(), Err(expected));
        }
    }
}

#[test]
fn prepaid_capacity_and_its_accounting_debit_do_not_disclose_hidden_limits() {
    let mut observations = Vec::new();
    for capacity in [1000, 1001] {
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(capacity)
            .pass_memory_bytes(10_000)
            .build();
        let (owner, resources) = run(
            &bounds,
            &[
                (ResourceBound::ProjectRecordSize, BoundRole::Attestation),
                (ResourceBound::PassMemory, BoundRole::Attestation),
            ],
        );
        let usage = precision_resource_bounds::ResourceUsage::default();
        let before = (format!("{usage:?}"), format!("{usage:#?}"));
        let mut reserved = resources
            .reserve_payload_bound(ResourceBound::ProjectRecordSize, &usage)
            .unwrap();
        reserved.consume(0).unwrap();
        resources
            .check_usage(ResourceBound::PassMemory, &usage, 0)
            .unwrap();
        assert_eq!(before, (format!("{usage:?}"), format!("{usage:#?}")));
        observations.push((
            resources.identity_bounds(),
            format!("{reserved:?}"),
            format!("{reserved:#?}"),
            before,
        ));
        assert!(
            owner
                .attestation()
                .unwrap()
                .iter()
                .any(|(bound, limit)| bound == ResourceBound::ProjectRecordSize
                    && limit.value() == capacity)
        );
    }
    assert_eq!(observations.first(), observations.last());
}

#[test]
fn full_bound_reservations_stay_charged_and_complete_after_original_exhaustion() {
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(7)
        .pass_memory_bytes(14)
        .build();
    let (owner, resources) = run(
        &bounds,
        &[
            (ResourceBound::ProjectRecordSize, BoundRole::Attestation),
            (ResourceBound::PassMemory, BoundRole::Attestation),
        ],
    );
    let usage = precision_resource_bounds::ResourceUsage::default();
    let first = resources
        .reserve_payload_bound(ResourceBound::ProjectRecordSize, &usage)
        .unwrap();
    let mut second = resources
        .reserve_payload_bound(ResourceBound::ProjectRecordSize, &usage)
        .unwrap();
    drop(first);
    let cause = ResourceRunError::Resource(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory,
        limit: 14,
        attempted: 15,
    });
    assert_eq!(resources.reserve_payload(&usage, 1).unwrap_err(), cause);
    second.consume(7).unwrap();
    assert_eq!(owner.validate_publication(), Err(cause));
    assert_eq!(owner.attestation(), Err(cause));
}

#[test]
fn caught_prepaid_overrun_keeps_its_original_record_cause_in_the_run() {
    let bounds = ResourceBounds::builder()
        .project_record_size_bytes(7)
        .pass_memory_bytes(14)
        .build();
    let (owner, resources) = run(
        &bounds,
        &[
            (ResourceBound::ProjectRecordSize, BoundRole::Attestation),
            (ResourceBound::PassMemory, BoundRole::Attestation),
        ],
    );
    let usage = precision_resource_bounds::ResourceUsage::default();
    let mut reserved = resources
        .reserve_payload_bound(ResourceBound::ProjectRecordSize, &usage)
        .unwrap();
    let cause = ResourceRunError::Resource(ResourceBoundError::LimitReached {
        bound: ResourceBound::ProjectRecordSize,
        limit: 7,
        attempted: 8,
    });
    assert_eq!(reserved.consume(8), Err(cause));
    reserved.consume(7).unwrap();
    assert_eq!(owner.validate_publication(), Err(cause));
}

#[test]
fn opaque_usage_never_admits_undeclared_or_non_byte_prepayment() {
    for bound in ResourceBound::iter() {
        let (owner, resources) = run(&ResourceBounds::default(), &[]);
        let usage = precision_resource_bounds::ResourceUsage::default();
        let cause = ResourceRunError::Undeclared { bound };
        assert_eq!(resources.check_usage(bound, &usage, 0), Err(cause));
        assert_eq!(resources.charge_usage(bound, &usage, 0), Err(cause));
        assert_eq!(
            resources.reserve_payload_bound(bound, &usage).unwrap_err(),
            cause
        );
        assert_eq!(owner.validate_publication(), Err(cause));
        if bound.unit() != precision_resource_bounds::BoundUnit::Bytes {
            let (owner, resources) = run(&limited(bound, 0), &[(bound, BoundRole::Attestation)]);
            let cause = ResourceRunError::PayloadUnitRequired { bound };
            assert_eq!(
                resources.reserve_payload_bound(bound, &usage).unwrap_err(),
                cause
            );
            assert_eq!(owner.validate_publication(), Err(cause));
        }
    }
}

#[test]
fn concurrent_shared_debits_admit_exactly_the_configured_capacity() {
    let (owner, resources) = run(
        &limited(ResourceBound::EntryCount, 257),
        &[(ResourceBound::EntryCount, BoundRole::Attestation)],
    );
    let usage = precision_resource_bounds::ResourceUsage::default();
    let admitted: usize = thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let resources = resources.clone();
                let usage = usage.clone();
                scope.spawn(move || {
                    (0..40)
                        .filter(|_| {
                            resources
                                .charge_usage(ResourceBound::EntryCount, &usage, 1)
                                .is_ok()
                        })
                        .count()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .sum()
    });
    assert_eq!(admitted, 257);
    assert_eq!(
        owner.validate_publication(),
        Err(ResourceRunError::Resource(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::EntryCount,
                limit: 257,
                attempted: 258
            }
        ))
    );
}

#[test]
fn shared_accounting_keeps_each_completed_scopes_refusal_state_independent() {
    let bounds = limited(ResourceBound::PassMemory, 20);
    let (first_owner, first) = run(
        &bounds,
        &[(ResourceBound::PassMemory, BoundRole::Attestation)],
    );
    let (second_owner, second) = run(
        &bounds,
        &[(ResourceBound::PassMemory, BoundRole::Attestation)],
    );
    let usage = precision_resource_bounds::ResourceUsage::default();
    first
        .charge_usage(ResourceBound::PassMemory, &usage, 7)
        .unwrap();
    let producing_attestation = first_owner.attestation().unwrap();
    let cause = ResourceRunError::Resource(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory,
        limit: 20,
        attempted: 21,
    });
    assert_eq!(
        second.charge_usage(ResourceBound::PassMemory, &usage, 14),
        Err(cause)
    );
    assert_eq!(second_owner.validate_publication(), Err(cause));
    first_owner.validate_publication().unwrap();
    assert_eq!(first_owner.attestation().unwrap(), producing_attestation);
}

#[test]
fn live_and_retained_memory_share_each_admission_order() {
    for live_first in [false, true] {
        let bounds = limited(ResourceBound::PassMemory, 100);
        let (_, resources) = run(
            &bounds,
            &[(ResourceBound::PassMemory, BoundRole::Attestation)],
        );
        let usage = precision_resource_bounds::ResourceUsage::default();
        let live = if live_first {
            let live = resources.reserve_live_memory(&usage, 30).unwrap();
            resources
                .charge_usage(ResourceBound::PassMemory, &usage, 40)
                .unwrap();
            live
        } else {
            resources
                .charge_usage(ResourceBound::PassMemory, &usage, 40)
                .unwrap();
            resources.reserve_live_memory(&usage, 30).unwrap()
        };
        let cause = ResourceRunError::Resource(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 100,
            attempted: 101,
        });
        assert_eq!(
            resources.charge_usage(ResourceBound::PassMemory, &usage, 31),
            Err(cause)
        );
        resources
            .charge_usage(ResourceBound::PassMemory, &usage, 30)
            .unwrap();
        drop(live);
        resources
            .charge_usage(ResourceBound::PassMemory, &usage, 30)
            .unwrap();
    }
}

#[test]
fn concurrent_live_and_retained_admissions_cannot_exceed_the_shared_limit() {
    let bounds = limited(ResourceBound::PassMemory, 100);
    let (_, resources) = run(
        &bounds,
        &[(ResourceBound::PassMemory, BoundRole::Attestation)],
    );
    let usage = precision_resource_bounds::ResourceUsage::default();
    let barrier = std::sync::Barrier::new(2);
    let (live, retained) = thread::scope(|scope| {
        let live = scope.spawn(|| {
            barrier.wait();
            resources.reserve_live_memory(&usage, 60)
        });
        let retained = scope.spawn(|| {
            barrier.wait();
            resources.charge_usage(ResourceBound::PassMemory, &usage, 60)
        });
        (live.join().unwrap(), retained.join().unwrap())
    });
    assert_ne!(live.is_ok(), retained.is_ok());
    let refused = ResourceRunError::Resource(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory,
        limit: 100,
        attempted: 120,
    });
    if let Err(error) = live {
        assert_eq!(error, refused);
    }
    if let Err(error) = retained {
        assert_eq!(error, refused);
    }
}

#[test]
fn adoption_preserves_siblings_and_rejects_a_different_account() {
    let bounds = limited(ResourceBound::PassMemory, 100);
    let (_, resources) = run(
        &bounds,
        &[(ResourceBound::PassMemory, BoundRole::Attestation)],
    );
    let (_, other_resources) = run(
        &bounds,
        &[(ResourceBound::PassMemory, BoundRole::Attestation)],
    );
    let usage = precision_resource_bounds::ResourceUsage::default();
    let other = precision_resource_bounds::ResourceUsage::default();
    resources
        .charge_usage(ResourceBound::PassMemory, &usage, 40)
        .unwrap();
    let sibling = resources.reserve_live_memory(&usage, 30).unwrap();
    let mut output = resources.reserve_live_memory(&usage, 20).unwrap();
    assert_eq!(
        other_resources.adopt_live_memory(&other, &mut output),
        Err(ResourceRunError::MemoryAccountMismatch)
    );
    resources.adopt_live_memory(&usage, &mut output).unwrap();
    assert_eq!(
        resources.charge_usage(ResourceBound::PassMemory, &usage, 11),
        Err(ResourceRunError::Resource(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 100,
                attempted: 101,
            }
        ))
    );
    drop(output);
    drop(sibling);
    resources
        .charge_usage(ResourceBound::PassMemory, &usage, 40)
        .unwrap();
}

#[test]
fn a_deadline_binding_keeps_exact_duration_and_refuses_fractional_mismatches() {
    use std::time::Duration;
    let bounds = ResourceBounds::builder().pass_time_budget_ms(7).build();
    let (owner, resources) = run(
        &bounds,
        &[(ResourceBound::PassTimeBudget, BoundRole::Attestation)],
    );
    resources
        .require_time_budget(Duration::from_millis(7))
        .unwrap();
    owner.validate_publication().unwrap();
    assert_eq!(
        owner
            .attestation()
            .unwrap()
            .iter()
            .map(|(bound, limit)| (bound, limit.value()))
            .collect::<Vec<_>>(),
        [(ResourceBound::PassTimeBudget, 7)]
    );
    for supplied in [
        Duration::from_millis(6),
        Duration::from_millis(8),
        Duration::from_millis(7) + Duration::from_nanos(1),
        Duration::MAX,
    ] {
        let (owner, resources) = run(
            &bounds,
            &[(ResourceBound::PassTimeBudget, BoundRole::Attestation)],
        );
        let cause = ResourceRunError::TimeBudgetMismatch {
            configured: Duration::from_millis(7),
            supplied,
        };
        assert_eq!(resources.require_time_budget(supplied), Err(cause));
        resources.check(ResourceBound::PassTimeBudget, 0).unwrap();
        assert_eq!(owner.validate_publication(), Err(cause));
    }
    let (owner, resources) = run(&bounds, &[]);
    assert_eq!(
        resources.require_time_budget(Duration::ZERO),
        Err(ResourceRunError::Undeclared {
            bound: ResourceBound::PassTimeBudget
        })
    );
    assert_eq!(
        owner.validate_publication(),
        Err(ResourceRunError::Undeclared {
            bound: ResourceBound::PassTimeBudget
        })
    );
}

#[test]
fn any_identity_reach_wins_in_both_site_and_provider_union_orders() {
    for bound in ResourceBound::iter() {
        let identity: BoundDeclarations = [(bound, BoundRole::Identity)].into_iter().collect();
        let attestation: BoundDeclarations =
            [(bound, BoundRole::Attestation)].into_iter().collect();
        for roles in [
            [
                BoundRole::Attestation,
                BoundRole::Identity,
                BoundRole::Attestation,
            ],
            [
                BoundRole::Identity,
                BoundRole::Attestation,
                BoundRole::Identity,
            ],
        ] {
            let combined: BoundDeclarations = roles.into_iter().map(|role| (bound, role)).collect();
            assert_eq!(combined, identity);
        }
        let mut left = identity.clone();
        left.extend(&attestation);
        let mut right = attestation;
        right.extend(&identity);
        assert_eq!(left, identity);
        assert_eq!(right, identity);
    }
}

#[test]
fn identity_records_every_declared_content_bound_and_excludes_whole_run_and_unused_configuration() {
    let bounds = ResourceBounds::builder()
        .declared_structure_size_bytes(7)
        .pass_memory_bytes(100)
        .build();
    let declarations = [
        (ResourceBound::DeclaredStructureSize, BoundRole::Identity),
        (ResourceBound::PassMemory, BoundRole::Attestation),
    ];
    let (first_owner, first) = run(&bounds, &declarations);
    assert_eq!(
        serde_json::to_string(&first.identity_bounds()).unwrap(),
        r#"{"declared-structure-size":"7"}"#
    );
    assert_eq!(
        first_owner.attestation().unwrap(),
        RunAttestation::default()
    );
    first.check(ResourceBound::PassMemory, 90).unwrap();
    assert_eq!(
        serde_json::to_string(&first_owner.attestation().unwrap()).unwrap(),
        r#"{"pass-memory":"100"}"#
    );
    let changed_global = ResourceBounds::builder()
        .declared_structure_size_bytes(7)
        .pass_memory_bytes(200)
        .api_request_size_bytes(0)
        .build();
    let (second_owner, second) = run(&changed_global, &declarations);
    second.check(ResourceBound::PassMemory, 90).unwrap();
    assert_eq!(first.identity_bounds(), second.identity_bounds());
    assert_ne!(
        first_owner.attestation().unwrap(),
        second_owner.attestation().unwrap()
    );
    let (_changed_owner, changed_item) = run(
        &limited(ResourceBound::DeclaredStructureSize, 8),
        &declarations,
    );
    assert_ne!(first.identity_bounds(), changed_item.identity_bounds());
}

#[test]
fn every_declared_bound_admits_zero_exact_and_maximum_without_clamping() {
    for bound in ResourceBound::iter() {
        for role in [BoundRole::Identity, BoundRole::Attestation] {
            for capacity in [0, 7, u64::MAX] {
                let (owner, execution) = run(&limited(bound, capacity), &[(bound, role)]);
                execution.check(bound, 0).unwrap();
                execution.check(bound, capacity).unwrap();
                assert_eq!(execution.checked_total(bound, capacity, 0), Ok(capacity));
                execution.validate_publication().unwrap();
                owner.validate_publication().unwrap();
                if role == BoundRole::Identity {
                    execution.check_item(bound, capacity).unwrap();
                    assert_eq!(
                        execution.checked_item_total(bound, capacity, 0),
                        Ok(capacity)
                    );
                }
            }
        }
    }
}

#[test]
fn caught_whole_run_capacity_and_overflow_refusals_survive_clones() {
    for bound in ResourceBound::iter() {
        for capacity in [0, 7, u64::MAX] {
            let (owner, execution) = run(
                &limited(bound, capacity),
                &[(bound, BoundRole::Attestation)],
            );
            let expected = if let Some(attempted) = capacity.checked_add(1) {
                ResourceBoundError::LimitReached {
                    bound,
                    limit: capacity,
                    attempted,
                }
            } else {
                ResourceBoundError::AccountingOverflow {
                    bound,
                    current: capacity,
                    additional: 1,
                }
            };
            let caught = execution
                .clone()
                .checked_total(bound, capacity, 1)
                .unwrap_err();
            assert_eq!(caught, ResourceRunError::Resource(expected));
            assert_eq!(caught.source().unwrap().downcast_ref(), Some(&expected));
            execution.check(bound, 0).unwrap();
            assert_eq!(execution.validate_publication(), Err(caught));
            assert_eq!(owner.attestation(), Err(caught));
            assert_eq!(owner.validate_publication(), Err(caught));
        }
    }
}

#[test]
fn a_per_item_refusal_keeps_independent_items_and_publication_admissible() {
    for bound in ResourceBound::iter() {
        let (owner, execution) = run(&limited(bound, 7), &[(bound, BoundRole::Identity)]);
        let error = execution.check_item(bound, 8).unwrap_err();
        let ItemBoundError::Refused(refusal) = error else {
            panic!("identity reach must be per item")
        };
        let expected = ResourceBoundError::LimitReached {
            bound,
            limit: 7,
            attempted: 8,
        };
        assert_eq!(refusal.cause(), &expected);
        assert_eq!(refusal.source().unwrap().downcast_ref(), Some(&expected));
        execution.check_item(bound, 7).unwrap();
        execution.validate_publication().unwrap();
        assert_eq!(owner.attestation().unwrap(), RunAttestation::default());
        assert_eq!(execution.identity_bounds().iter().count(), 1);
    }
}

#[test]
fn per_item_accounting_preserves_overflow_as_a_typed_item_refusal() {
    let (owner, execution) = run(
        &limited(ResourceBound::DeclaredStructureSize, u64::MAX),
        &[(ResourceBound::DeclaredStructureSize, BoundRole::Identity)],
    );
    let ItemBoundError::Refused(refusal) = execution
        .checked_item_total(ResourceBound::DeclaredStructureSize, u64::MAX, 1)
        .unwrap_err()
    else {
        panic!("identity overflow must retain a per-item cause")
    };
    assert_eq!(
        refusal.cause(),
        &ResourceBoundError::AccountingOverflow {
            bound: ResourceBound::DeclaredStructureSize,
            current: u64::MAX,
            additional: 1,
        }
    );
    execution.validate_publication().unwrap();
    owner.validate_publication().unwrap();
}

#[test]
fn requesting_per_item_treatment_of_a_whole_run_bound_permanently_refuses_publication() {
    for bound in ResourceBound::iter() {
        for cumulative in [false, true] {
            let (owner, execution) = run(&limited(bound, 7), &[(bound, BoundRole::Attestation)]);
            let expected = ResourceRunError::IdentityRequired { bound };
            if cumulative {
                assert_eq!(
                    execution.checked_item_total(bound, 0, 0),
                    Err(ItemBoundError::Run(expected))
                );
            } else {
                assert_eq!(
                    execution.check_item(bound, 0),
                    Err(ItemBoundError::Run(expected))
                );
            }
            execution.check(bound, 0).unwrap();
            assert_eq!(execution.validate_publication(), Err(expected));
            assert_eq!(owner.validate_publication(), Err(expected));
        }
    }
}

#[test]
fn every_undeclared_read_path_refuses_the_run_even_when_the_configured_capacity_would_admit_it() {
    for bound in ResourceBound::iter() {
        for path in 0..5 {
            let (owner, execution) = run(&ResourceBounds::default(), &[]);
            let expected = ResourceRunError::Undeclared { bound };
            match path {
                0 => assert_eq!(execution.check(bound, 0), Err(expected)),
                1 => assert_eq!(execution.checked_total(bound, 0, 0), Err(expected)),
                2 => assert_eq!(
                    execution.check_item(bound, 0),
                    Err(ItemBoundError::Run(expected))
                ),
                3 => assert_eq!(
                    execution.checked_item_total(bound, 0, 0),
                    Err(ItemBoundError::Run(expected))
                ),
                _ => assert_eq!(execution.stop(bound), Err(expected)),
            }
            assert_eq!(execution.validate_publication(), Err(expected));
            assert_eq!(owner.attestation(), Err(expected));
        }
    }
}

#[test]
fn an_observed_deadline_is_recorded_without_fabricating_an_attempted_numeric_usage() {
    let (owner, execution) = run(
        &ResourceBounds::default(),
        &[(ResourceBound::PassTimeBudget, BoundRole::Attestation)],
    );
    let expected = ResourceRunError::Stopped {
        bound: ResourceBound::PassTimeBudget,
    };
    assert_eq!(execution.stop(ResourceBound::PassTimeBudget), Err(expected));
    assert_eq!(execution.validate_publication(), Err(expected));
    assert_eq!(owner.attestation(), Err(expected));
}

#[test]
fn concurrent_caught_refusals_cannot_clear_the_shared_run_failure() {
    let (owner, execution) = run(
        &limited(ResourceBound::PassMemory, 7),
        &[(ResourceBound::PassMemory, BoundRole::Attestation)],
    );
    thread::scope(|scope| {
        for attempted in [8, 9, 10, 11] {
            let worker = execution.clone();
            scope.spawn(move || {
                assert!(worker.check(ResourceBound::PassMemory, attempted).is_err());
            });
        }
    });
    let error = execution.validate_publication().unwrap_err();
    assert!(matches!(
        error,
        ResourceRunError::Resource(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 7,
            attempted: 8..=11,
        })
    ));
    assert_eq!(execution.clone().validate_publication(), Err(error));
    assert_eq!(owner.attestation(), Err(error));
}

#[test]
fn the_first_whole_run_cause_is_retained_after_later_different_failures() {
    let (owner, execution) = run(
        &limited(ResourceBound::PassMemory, 7),
        &[(ResourceBound::PassMemory, BoundRole::Attestation)],
    );
    let first = execution.check(ResourceBound::PassMemory, 8).unwrap_err();
    assert_eq!(
        execution.check(ResourceBound::QueueLength, 0),
        Err(ResourceRunError::Undeclared {
            bound: ResourceBound::QueueLength,
        })
    );
    assert_eq!(execution.validate_publication(), Err(first));
    assert_eq!(owner.validate_publication(), Err(first));
}

#[test]
fn producer_debug_does_not_disclose_whole_run_capacities() {
    let declarations = [(ResourceBound::PassMemory, BoundRole::Attestation)];
    let (_first_owner, first) = run(&limited(ResourceBound::PassMemory, 1000), &declarations);
    let (_second_owner, second) = run(&limited(ResourceBound::PassMemory, 1001), &declarations);
    first.check(ResourceBound::PassMemory, 0).unwrap();
    second.check(ResourceBound::PassMemory, 0).unwrap();
    assert_eq!(first.identity_bounds(), second.identity_bounds());
    first.validate_publication().unwrap();
    second.validate_publication().unwrap();
    assert_eq!(format!("{first:?}"), format!("{second:?}"));
    assert_eq!(format!("{first:#?}"), format!("{second:#?}"));
}

#[test]
fn serialized_projections_keep_kebab_names_and_exact_decimal_capacities() {
    let (owner, execution) = run(
        &ResourceBounds::builder()
            .declared_structure_size_bytes(u64::MAX)
            .pass_memory_bytes(0)
            .build(),
        &[
            (ResourceBound::DeclaredStructureSize, BoundRole::Identity),
            (ResourceBound::PassMemory, BoundRole::Attestation),
        ],
    );
    execution.check(ResourceBound::PassMemory, 0).unwrap();
    let identity = r#"{"declared-structure-size":"18446744073709551615"}"#;
    let attestation = r#"{"pass-memory":"0"}"#;
    assert_eq!(
        serde_json::to_string(&execution.identity_bounds()).unwrap(),
        identity
    );
    assert_eq!(
        serde_json::from_str::<IdentityBounds>(identity).unwrap(),
        execution.identity_bounds()
    );
    assert_eq!(
        serde_json::to_string(&owner.attestation().unwrap()).unwrap(),
        attestation
    );
    assert_eq!(
        serde_json::from_str::<RunAttestation>(attestation).unwrap(),
        owner.attestation().unwrap()
    );
    for invalid in [
        r#"{"declared_structure_size_bytes":"7"}"#,
        r#"{"unknown":"7"}"#,
        r#"{"declared-structure-size":7}"#,
        r#"{"declared-structure-size":"-1"}"#,
        r#"{"declared-structure-size":"18446744073709551616"}"#,
    ] {
        assert!(
            serde_json::from_str::<IdentityBounds>(invalid).is_err(),
            "{invalid}"
        );
        assert!(
            serde_json::from_str::<RunAttestation>(invalid).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn bounded_prepaid_capacity_keeps_the_original_limit_and_exact_smaller_reservation() {
    for configured in [0, 7, 19, 20, 1024] {
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(configured)
            .pass_memory_bytes(128)
            .build();
        let (owner, resources) = run(
            &bounds,
            &[
                (ResourceBound::ProjectRecordSize, BoundRole::Attestation),
                (ResourceBound::PassMemory, BoundRole::Attestation),
            ],
        );
        let usage = precision_resource_bounds::ResourceUsage::default();
        let mut reservation = resources
            .reserve_payload_bound_up_to(ResourceBound::ProjectRecordSize, &usage, 19)
            .unwrap();
        let capacity = configured.min(19);
        assert!(
            owner
                .attestation()
                .unwrap()
                .iter()
                .any(|(bound, limit)| bound == ResourceBound::ProjectRecordSize
                    && limit.value() == configured)
        );
        reservation.consume(capacity).unwrap();
        resources
            .charge_usage(ResourceBound::PassMemory, &usage, 128 - capacity)
            .unwrap();
        let expected = ResourceRunError::Resource(ResourceBoundError::LimitReached {
            bound: ResourceBound::ProjectRecordSize,
            limit: capacity,
            attempted: capacity + 1,
        });
        assert_eq!(reservation.consume(1), Err(expected));
        assert_eq!(owner.validate_publication(), Err(expected));
        drop(reservation);
        assert_eq!(
            resources.check_usage(ResourceBound::PassMemory, &usage, 1),
            Err(ResourceRunError::Resource(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 128,
                    attempted: 129,
                }
            ))
        );
    }
}

#[test]
fn bounded_prepaid_zero_still_checks_original_declarations_and_units() {
    for bound in ResourceBound::iter() {
        let (_, resources) = run(&ResourceBounds::default(), &[]);
        let usage = precision_resource_bounds::ResourceUsage::default();
        let expected = ResourceRunError::Undeclared { bound };
        assert_eq!(
            resources
                .reserve_payload_bound_up_to(bound, &usage, 0)
                .unwrap_err(),
            expected
        );
        assert_eq!(resources.validate_publication(), Err(expected));
        if bound.unit() != precision_resource_bounds::BoundUnit::Bytes {
            let (_, resources) = run(
                &ResourceBounds::default(),
                &[(bound, BoundRole::Attestation)],
            );
            let expected = ResourceRunError::PayloadUnitRequired { bound };
            assert_eq!(
                resources
                    .reserve_payload_bound_up_to(bound, &usage, 0)
                    .unwrap_err(),
                expected
            );
            assert_eq!(resources.validate_publication(), Err(expected));
        }
    }
}

#[test]
fn bounded_prepaid_debug_keeps_configured_capacity_information_opaque() {
    let mut observations = Vec::new();
    for capacity in [1024, 1025] {
        let bounds = ResourceBounds::builder()
            .project_record_size_bytes(capacity)
            .pass_memory_bytes(128)
            .build();
        let (_, resources) = run(
            &bounds,
            &[
                (ResourceBound::ProjectRecordSize, BoundRole::Attestation),
                (ResourceBound::PassMemory, BoundRole::Attestation),
            ],
        );
        let usage = precision_resource_bounds::ResourceUsage::default();
        let reservation = resources
            .reserve_payload_bound_up_to(ResourceBound::ProjectRecordSize, &usage, 19)
            .unwrap();
        observations.push((format!("{reservation:?}"), format!("{usage:?}")));
    }
    assert_eq!(observations.first(), observations.last());
}

#[test]
fn composite_memory_check_includes_live_siblings_and_the_enclosing_facade() {
    let producer_bounds = ResourceBounds::builder().pass_memory_bytes(100).build();
    let enclosing_bounds = ResourceBounds::builder().pass_memory_bytes(80).build();
    let (_, producer) = run(
        &producer_bounds,
        &[(ResourceBound::PassMemory, BoundRole::Attestation)],
    );
    let (_, enclosing) = run(
        &enclosing_bounds,
        &[(ResourceBound::PassMemory, BoundRole::Attestation)],
    );
    let usage = precision_resource_bounds::ResourceUsage::default();
    let mut reservation = None;
    producer
        .admit_composite_live_memory(&usage, Some(&enclosing), None, &mut reservation, 50)
        .unwrap();
    assert_eq!(
        producer.check_composite_live_memory(&usage, Some(&enclosing), 30),
        Ok(())
    );
    assert_eq!(
        producer.check_composite_live_memory(&usage, Some(&enclosing), 31),
        Err(ResourceRunError::Resource(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 80,
                attempted: 81,
            }
        ))
    );
    drop(reservation);
    assert_eq!(
        producer.check_composite_live_memory(&usage, None, 100),
        Ok(())
    );
}

#[test]
fn producers_can_read_a_declared_identity_limit_but_never_a_whole_run_capacity() {
    for bound in ResourceBound::iter() {
        let bounds = limited(bound, 47);
        let (owner, execution) = run(&bounds, &[(bound, BoundRole::Identity)]);
        assert_eq!(execution.identity_limit(bound).unwrap().value(), 47);
        owner.validate_publication().unwrap();

        let (owner, execution) = run(&bounds, &[(bound, BoundRole::Attestation)]);
        let wrong_role = ResourceRunError::IdentityRequired { bound };
        assert_eq!(execution.identity_limit(bound), Err(wrong_role));
        assert_eq!(owner.validate_publication(), Err(wrong_role));

        let (owner, execution) = run(&bounds, &[]);
        let absent = ResourceRunError::Undeclared { bound };
        assert_eq!(execution.identity_limit(bound), Err(absent));
        assert_eq!(owner.validate_publication(), Err(absent));
    }
}
