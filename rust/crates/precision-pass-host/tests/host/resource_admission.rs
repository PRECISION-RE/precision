//! Caught whole-run resource failures cannot turn into accepted pass output.

use std::error::Error;
use std::sync::Arc;

use precision_clock::{Clock, ManualClock};
use precision_pass_host::{PassBudget, PassSelection, PassStop, PassTrigger};
use precision_resource_bounds::{BoundRole, ResourceBound, ResourceBoundError, ResourceBounds};

use crate::common::{ScriptedPass, built_in, host, host_with_clock};

#[test]
fn request_authority_can_cross_the_owned_response_boundary() {
    fn assert_send_sync<T: Send + Sync + 'static>() {}
    assert_send_sync::<precision_pass_host::PassContext>();
    assert_send_sync::<precision_resource_bounds::ResourceRunOwner>();
}

fn caught_resource_failure_is_retained(
    bound: ResourceBound,
    charge: impl Fn(&mut PassBudget<'_>) -> Result<(), PassStop>,
) {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(bound, 0);
    let (host, record) = host(bounds, PassSelection::normal());
    let pass = ScriptedPass::new(built_in("caught-resource-failure"), |context: &_| {
        let refused = charge(&mut PassBudget::new(context));
        assert!(refused.is_err());
        context.check_bound(bound, 0)?;
        Ok("output after a caught whole-run refusal")
    })
    .declaring(PassBudget::resource_declarations());

    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();
    assert_eq!(failure.identity(), &built_in("caught-resource-failure"));
    let mut cause: &dyn Error = &failure;
    let actual = loop {
        if let Some(cause) = cause.downcast_ref::<ResourceBoundError>() {
            break *cause;
        }
        cause = cause.source().expect("the original typed resource cause");
    };
    assert_eq!(
        actual,
        ResourceBoundError::LimitReached {
            bound,
            limit: 0,
            attempted: 1,
        }
    );
    assert_eq!(
        record.running(),
        [] as [precision_pass_host::PassIdentity; 0]
    );
    let healthy = ScriptedPass::new(built_in("healthy-after-refusal"), |_: &_| {
        Ok::<_, PassStop>("independent output")
    });
    assert_eq!(
        host.run(&healthy, PassTrigger::Requested)
            .unwrap()
            .continue_value()
            .expect("pass completed")
            .into_output(),
        "independent output"
    );
}

#[test]
fn caught_memory_refusal_cannot_publish_pass_output() {
    caught_resource_failure_is_retained(ResourceBound::PassMemory, |budget| {
        budget.charge_payload(1)
    });
}

#[test]
fn caught_entry_refusal_cannot_publish_pass_output() {
    caught_resource_failure_is_retained(ResourceBound::EntryCount, |budget| budget.charge::<()>(0));
}

#[test]
fn caught_queue_refusal_cannot_publish_pass_output() {
    caught_resource_failure_is_retained(ResourceBound::QueueLength, |budget| budget.queue(1));
}

#[test]
fn producer_context_debug_does_not_reveal_admitting_whole_run_capacities() {
    let clock = Arc::new(ManualClock::new());
    let observe = ScriptedPass::new(built_in("observe-context"), |context: &_| {
        context.check_bound(ResourceBound::PassMemory, 0)?;
        Ok((format!("{context:?}"), format!("{context:#?}")))
    })
    .declaring(
        [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect(),
    );
    let observations: Vec<_> = [1000, 1001]
        .into_iter()
        .map(|capacity| {
            let bounds = ResourceBounds::builder()
                .pass_memory_bytes(capacity)
                .build();
            let (host, _) = host_with_clock(
                bounds,
                PassSelection::normal(),
                Arc::clone(&clock) as Arc<dyn Clock>,
            );
            host.run(&observe, PassTrigger::Requested)
                .unwrap()
                .continue_value()
                .expect("pass completed")
                .into_output()
        })
        .collect();
    assert_eq!(observations.first(), observations.last());
}

#[test]
fn a_caught_undeclared_zero_check_refuses_the_hosted_run() {
    let (host, record) = host(ResourceBounds::default(), PassSelection::normal());
    let pass = ScriptedPass::new(built_in("undeclared-zero"), |context: &_| {
        assert!(context.check_bound(ResourceBound::InputSize, 0).is_err());
        Ok(())
    });
    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();
    assert!(matches!(
        failure.kind(),
        precision_pass_host::PassFailureKind::Stopped(PassStop::ResourceAdmission(
            precision_resource_bounds::ResourceRunError::Undeclared {
                bound: ResourceBound::InputSize
            }
        ))
    ));
    assert_eq!(
        record.running(),
        [] as [precision_pass_host::PassIdentity; 0]
    );
}

#[test]
fn a_fresh_budget_cannot_reset_the_same_contexts_cumulative_memory() {
    let bounds = ResourceBounds::builder().pass_memory_bytes(16).build();
    let (host, _) = host(bounds, PassSelection::normal());
    let pass = ScriptedPass::new(built_in("fresh-budget"), |context: &_| {
        PassBudget::new(context).charge_payload(10)?;
        assert!(matches!(
            PassBudget::new(context).charge_payload(7),
            Err(PassStop::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 16,
                attempted: 17
            }))
        ));
        Ok(())
    })
    .declaring(PassBudget::resource_declarations());
    let failure = host.run(&pass, PassTrigger::Requested).unwrap_err();
    assert!(matches!(
        failure.kind(),
        precision_pass_host::PassFailureKind::Stopped(PassStop::Bound(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 16,
                attempted: 17
            }
        ))
    ));
}

#[test]
fn producer_scopes_share_usage_and_the_original_deadline_without_sharing_refusals() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::{ResourceRunError, ResourceRunOwner};
    use std::time::Duration;
    let bounds = ResourceBounds::builder()
        .pass_time_budget_ms(100)
        .pass_memory_bytes(16)
        .build();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let outer = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let inner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let clock = Arc::new(ManualClock::new());
    let context = PassContext::builder()
        .resources(outer.resources())
        .deadline(Deadline::starting_with(
            Arc::clone(&clock) as Arc<dyn Clock>,
            bounds.pass_time_budget(),
        ))
        .build();
    PassBudget::new(&context).charge_payload(10).unwrap();
    let scoped = context.with_resources(inner.resources());
    assert!(matches!(
        PassBudget::new(&scoped).charge_payload(7),
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 16,
            attempted: 17
        }))
    ));
    outer.validate_publication().unwrap();
    assert!(inner.validate_publication().is_err());
    clock.advance(Duration::from_millis(100));
    assert!(matches!(
        scoped.checkpoint(),
        Err(PassStop::DeadlineReached)
    ));
    assert!(matches!(
        context.checkpoint(),
        Err(PassStop::DeadlineReached)
    ));
    assert_eq!(
        outer.validate_publication(),
        Err(ResourceRunError::Stopped {
            bound: ResourceBound::PassTimeBudget
        })
    );
}

#[test]
fn bound_producer_context_retains_parent_identity_and_deadline() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::ResourceRunOwner;
    use std::time::Duration;

    let bounds = ResourceBounds::builder()
        .pass_time_budget_ms(100)
        .pass_memory_bytes(1_000_000)
        .build();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let parent = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let clock = Arc::new(ManualClock::new());
    let deadline = Deadline::starting_with(
        Arc::clone(&clock) as Arc<dyn Clock>,
        bounds.pass_time_budget(),
    );
    let context = PassContext::builder()
        .resources(parent.resources())
        .deadline(deadline.clone())
        .build();
    PassBudget::new(&context).charge_payload(120).unwrap();
    let (owner, producer) = context.producer_scope(&bounds, &declarations).unwrap();
    assert!(producer.owns_producer_memory(&owner));
    let unrelated = PassContext::builder()
        .resources(owner.resources())
        .deadline(deadline)
        .build();
    assert!(!unrelated.owns_producer_memory(&owner));
    PassBudget::new(&producer).charge_payload(80).unwrap();
    clock.advance(Duration::from_millis(100));
    assert!(matches!(
        producer.checkpoint(),
        Err(PassStop::DeadlineReached)
    ));
    assert!(matches!(
        context.checkpoint(),
        Err(PassStop::DeadlineReached)
    ));
}

#[test]
fn a_rebound_scope_cannot_attest_a_different_deadline_capacity() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::{ResourceRunError, ResourceRunOwner};
    use std::time::Duration;
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let bounds = ResourceBounds::builder().pass_time_budget_ms(100).build();
    let outer = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(outer.resources())
        .deadline(Deadline::starting_with(
            std::sync::Arc::new(precision_clock::ManualClock::new()),
            bounds.pass_time_budget(),
        ))
        .build();
    let bounds = ResourceBounds::builder().pass_time_budget_ms(101).build();
    let inner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let cause = ResourceRunError::TimeBudgetMismatch {
        configured: Duration::from_millis(101),
        supplied: Duration::from_millis(100),
    };
    let rebound = context.with_resources(inner.resources());
    assert!(
        matches!(rebound.checkpoint(), Err(PassStop::ResourceAdmission(actual)) if actual == cause)
    );
    assert_eq!(inner.validate_publication(), Err(cause));
    outer.validate_publication().unwrap();
}

#[test]
fn hosted_execution_validates_the_callers_actual_run_instead_of_a_fresh_one() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::{ResourceRunError, ResourceRunOwner};
    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(owner.resources())
        .deadline(Deadline::starting_now(bounds.pass_time_budget()))
        .build();
    let (host, record) = host(ResourceBounds::default(), PassSelection::normal());
    let pass = ScriptedPass::new(built_in("actual-run"), |_: &_| Ok(()))
        .declaring(PassBudget::resource_declarations());
    let result = host.run_with_context(&pass, PassTrigger::Requested, &context, |context| {
        assert!(PassBudget::new(context).charge_payload(1).is_err());
        Ok(std::ops::ControlFlow::Continue("caught in the actual run"))
    });
    let cause = ResourceBoundError::LimitReached {
        bound: ResourceBound::PassMemory,
        limit: 0,
        attempted: 1,
    };
    let failure = result.unwrap_err();
    assert!(
        matches!(failure.kind(), precision_pass_host::PassFailureKind::Stopped(PassStop::Bound(actual)) if *actual == cause)
    );
    assert_eq!(
        owner.validate_publication(),
        Err(ResourceRunError::Resource(cause))
    );
    assert_eq!(
        record.running(),
        [] as [precision_pass_host::PassIdentity; 0]
    );
}

#[test]
fn complete_identity_declarations_are_checked_even_when_the_path_is_untaken() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::{ResourceRunError, ResourceRunOwner};
    let bounds = ResourceBounds::default();
    let required = [(ResourceBound::DeclaredStructureSize, BoundRole::Identity)]
        .into_iter()
        .collect();
    let pass = ScriptedPass::new(built_in("untaken-identity"), |_: &_| Ok(())).declaring(required);
    let (host, _) = host(bounds, PassSelection::normal());
    for role in [
        None,
        Some(BoundRole::Attestation),
        Some(BoundRole::Identity),
    ] {
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        if let Some(role) = role {
            declarations.declare(ResourceBound::DeclaredStructureSize, role);
        }
        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_now(bounds.pass_time_budget()))
            .build();
        let result = host.run_with_context(&pass, PassTrigger::Requested, &context, |_| {
            Ok(std::ops::ControlFlow::Continue(()))
        });
        match role {
            None => {
                assert!(result.is_err());
                assert_eq!(
                    owner.validate_publication(),
                    Err(ResourceRunError::Undeclared {
                        bound: ResourceBound::DeclaredStructureSize
                    })
                );
            }
            Some(BoundRole::Attestation) => {
                assert!(result.is_err());
                assert_eq!(
                    owner.validate_publication(),
                    Err(ResourceRunError::IdentityRequired {
                        bound: ResourceBound::DeclaredStructureSize
                    })
                );
            }
            Some(BoundRole::Identity) => {
                assert!(result.unwrap().is_continue());
                assert!(
                    context
                        .resources()
                        .identity_bounds()
                        .iter()
                        .any(|(bound, _)| bound == ResourceBound::DeclaredStructureSize)
                );
                assert_eq!(
                    owner
                        .attestation()
                        .unwrap()
                        .iter()
                        .map(|(bound, _)| bound)
                        .collect::<Vec<_>>(),
                    [ResourceBound::PassTimeBudget]
                );
            }
        }
    }
}

#[test]
fn declaration_provider_panics_are_contained_and_clear_the_in_flight_record() {
    struct DeclarationPanics(precision_pass_host::PassIdentity);
    impl precision_pass_host::Pass for DeclarationPanics {
        type Output = ();
        fn identity(&self) -> &precision_pass_host::PassIdentity {
            &self.0
        }
        fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
            panic!("declaration provider failed")
        }
        fn run(
            &self,
            _: &precision_pass_host::PassContext,
        ) -> Result<std::ops::ControlFlow<()>, PassStop> {
            Ok(std::ops::ControlFlow::Continue(()))
        }
    }
    let (host, record) = host(ResourceBounds::default(), PassSelection::normal());
    let failure = host
        .run(
            &DeclarationPanics(built_in("declaration-panic")),
            PassTrigger::Requested,
        )
        .unwrap_err();
    assert!(
        matches!(failure.kind(), precision_pass_host::PassFailureKind::Panicked { message } if message == "declaration provider failed")
    );
    assert_eq!(
        record.running(),
        [] as [precision_pass_host::PassIdentity; 0]
    );
}

#[test]
fn a_fresh_context_cannot_replace_an_anchored_producer_account() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::{ResourceRunError, ResourceRunOwner};
    let bounds = ResourceBounds::default();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let parent = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let deadline = Deadline::starting_now(bounds.pass_time_budget());
    let context = PassContext::builder()
        .resources(parent.resources())
        .deadline(deadline.clone())
        .build();
    let (producer, original) = context.producer_scope(&bounds, &declarations).unwrap();
    let sibling_memory = precision_resource_bounds::ScopedMemory::new(&original);
    let sibling = sibling_memory.reserve(40).unwrap();
    let replacement = PassContext::builder()
        .resources(producer.resources())
        .deadline(deadline)
        .build();
    assert!(matches!(
        PassBudget::new(&replacement).charge_payload(20),
        Err(PassStop::ResourceAdmission(
            ResourceRunError::MemoryAccountMismatch
        ))
    ));
    assert_eq!(sibling_memory.retained_bytes(), 40);
    assert!(matches!(
        PassBudget::new(&original).charge_payload(20),
        Err(PassStop::ResourceAdmission(
            ResourceRunError::MemoryAccountMismatch
        ))
    ));
    assert_eq!(sibling_memory.retained_bytes(), 40);
    assert_eq!(
        producer.validate_publication(),
        Err(ResourceRunError::MemoryAccountMismatch)
    );
    drop(sibling);
}

#[test]
fn producer_deadlines_keep_original_start_and_all_inherited_scopes() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::ResourceRunOwner;
    use std::{sync::Arc, time::Duration};
    let clock = Arc::new(precision_clock::ManualClock::new());
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let bounds = ResourceBounds::builder().pass_time_budget_ms(100).build();
    let root = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let root_context = PassContext::builder()
        .resources(root.resources())
        .deadline(Deadline::starting_with(
            clock.clone(),
            bounds.pass_time_budget(),
        ))
        .build();
    clock.advance(Duration::from_millis(40));
    let mut context = root_context.clone();
    let mut owners = Vec::new();
    for milliseconds in [90, 80, 50, 100] {
        let child_bounds = ResourceBounds::builder()
            .pass_time_budget_ms(milliseconds)
            .build();
        let (owner, child) = context
            .producer_scope(&child_bounds, &declarations)
            .unwrap();
        owners.push(owner);
        context = child;
    }
    assert!(
        owners[2]
            .attestation()
            .unwrap()
            .iter()
            .any(|(bound, limit)| bound == ResourceBound::PassTimeBudget && limit.value() == 50)
    );
    let alias = context.with_resources(root.resources());
    clock.advance(Duration::from_millis(9));
    alias.checkpoint().unwrap();
    clock.advance(Duration::from_millis(1));
    assert!(matches!(alias.checkpoint(), Err(PassStop::DeadlineReached)));
    assert!(matches!(alias.checkpoint(), Err(PassStop::DeadlineReached)));
    assert!(matches!(
        owners[2].validate_publication(),
        Err(precision_resource_bounds::ResourceRunError::Stopped {
            bound: ResourceBound::PassTimeBudget
        })
    ));
}

#[test]
fn producer_scope_observes_parent_and_zero_child_deadlines() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::ResourceRunOwner;
    use std::{sync::Arc, time::Duration};
    for (parent_millis, child_millis) in [(50, 100), (100, 0)] {
        let clock = Arc::new(precision_clock::ManualClock::new());
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let bounds = ResourceBounds::builder()
            .pass_time_budget_ms(parent_millis)
            .build();
        let root = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(root.resources())
            .deadline(Deadline::starting_with(
                clock.clone(),
                bounds.pass_time_budget(),
            ))
            .build();
        let child_bounds = ResourceBounds::builder()
            .pass_time_budget_ms(child_millis)
            .build();
        let (_, child) = context
            .producer_scope(&child_bounds, &declarations)
            .unwrap();
        if child_millis != 0 {
            clock.advance(Duration::from_millis(49));
            child.checkpoint().unwrap();
            clock.advance(Duration::from_millis(1));
        }
        assert!(matches!(child.checkpoint(), Err(PassStop::DeadlineReached)));
    }
}

#[test]
fn an_alias_keeps_the_stopped_original_producer() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::ResourceRunOwner;
    let bounds = ResourceBounds::default();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let root = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(root.resources())
        .deadline(Deadline::starting_now(bounds.pass_time_budget()))
        .build();
    let (producer, child) = context.producer_scope(&bounds, &declarations).unwrap();
    let alias = child.with_resources(root.resources());
    assert!(
        producer
            .resources()
            .stop(ResourceBound::PassTimeBudget)
            .is_err()
    );
    assert!(matches!(alias.checkpoint(), Err(PassStop::DeadlineReached)));
    assert!(matches!(alias.checkpoint(), Err(PassStop::DeadlineReached)));
}

#[test]
fn an_elapsed_parent_refuses_before_a_producer_scope_escapes() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::{ProducerMemoryBindingError, ResourceRunOwner};
    use std::{sync::Arc, time::Duration};
    let clock = Arc::new(precision_clock::ManualClock::new());
    let bounds = ResourceBounds::builder().pass_time_budget_ms(50).build();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let root = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(root.resources())
        .deadline(Deadline::starting_with(
            clock.clone(),
            bounds.pass_time_budget(),
        ))
        .build();
    clock.advance(Duration::from_millis(50));
    let child_bounds = ResourceBounds::builder().pass_time_budget_ms(100).build();
    assert!(matches!(
        context.producer_scope(&child_bounds, &declarations),
        Err(ProducerMemoryBindingError::Stopped(
            PassStop::DeadlineReached
        ))
    ));
}

#[test]
fn caught_parent_refusal_stops_producer_construction_without_changing_generic_checkpoint() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::{
        ProducerMemoryBindingError, ResourceRunError, ResourceRunOwner,
    };

    let clock = Arc::new(ManualClock::new());
    let bounds = ResourceBounds::builder()
        .pass_memory_bytes(1_000_000)
        .build();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(owner.resources())
        .deadline(Deadline::starting_with(clock, bounds.pass_time_budget()))
        .build();
    let refused = context.check_bound(ResourceBound::PassMemory, 1_000_001);
    assert!(matches!(
        refused,
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 1_000_000,
            attempted: 1_000_001,
        }))
    ));
    assert!(context.checkpoint().is_ok());
    assert!(matches!(
        context.producer_scope(&bounds, &declarations),
        Err(ProducerMemoryBindingError::Resource(
            ResourceRunError::Resource(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 1_000_000,
                attempted: 1_000_001
            })
        ))
    ));
}

#[test]
fn elapsed_producer_deadline_precedes_a_later_parent_refusal_at_construction() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::{
        ProducerMemoryBindingError, ResourceRunError, ResourceRunOwner,
    };
    use std::time::Duration;

    let clock = Arc::new(ManualClock::new());
    let parent_bounds = ResourceBounds::builder()
        .pass_memory_bytes(1_000_000)
        .pass_time_budget_ms(100)
        .build();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let parent = ResourceRunOwner::builder()
        .bounds(&parent_bounds)
        .declarations(&declarations)
        .build();
    let context = PassContext::builder()
        .resources(parent.resources())
        .deadline(Deadline::starting_with(
            clock.clone(),
            parent_bounds.pass_time_budget(),
        ))
        .build();
    let producer_bounds = ResourceBounds::builder()
        .pass_memory_bytes(1_000_000)
        .pass_time_budget_ms(50)
        .build();
    let (producer, child) = context
        .producer_scope(&producer_bounds, &declarations)
        .unwrap();
    clock.advance(Duration::from_millis(50));
    let parent_refusal = context.check_bound(ResourceBound::PassMemory, 1_000_001);
    assert!(matches!(
        parent_refusal,
        Err(PassStop::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 1_000_000,
            attempted: 1_000_001,
        }))
    ));
    assert!(matches!(
        child.producer_scope(&producer_bounds, &declarations),
        Err(ProducerMemoryBindingError::Stopped(
            PassStop::DeadlineReached
        ))
    ));
    assert!(matches!(
        producer.validate_publication(),
        Err(ResourceRunError::Stopped {
            bound: ResourceBound::PassTimeBudget,
        })
    ));
    assert!(matches!(
        parent.validate_publication(),
        Err(ResourceRunError::Resource(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 1_000_000,
                attempted: 1_000_001
            }
        ))
    ));
}

#[test]
fn producer_account_validation_rejects_and_latches_a_fresh_same_run_context() {
    use precision_pass_host::{Deadline, PassContext};
    use precision_resource_bounds::{ResourceRunError, ResourceRunOwner};

    let bounds = ResourceBounds::default();
    let mut declarations = PassBudget::resource_declarations();
    declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
    let owner = ResourceRunOwner::builder()
        .bounds(&bounds)
        .declarations(&declarations)
        .build();
    let clock = Arc::new(ManualClock::new());
    let parent = PassContext::builder()
        .resources(owner.resources())
        .deadline(Deadline::starting_with(
            clock.clone(),
            bounds.pass_time_budget(),
        ))
        .build();
    let (producer, child) = parent.producer_scope(&bounds, &declarations).unwrap();
    assert!(child.validate_producer_memory_of(&producer).is_ok());
    let unrelated = PassContext::builder()
        .resources(producer.resources())
        .deadline(Deadline::starting_with(clock, bounds.pass_time_budget()))
        .build();
    assert!(matches!(
        unrelated.validate_producer_memory_of(&producer),
        Err(ResourceRunError::MemoryAccountMismatch)
    ));
    assert!(matches!(
        producer.validate_publication(),
        Err(ResourceRunError::MemoryAccountMismatch)
    ));
    assert!(matches!(
        child.checkpoint(),
        Err(PassStop::ResourceAdmission(
            ResourceRunError::MemoryAccountMismatch
        ))
    ));
}
