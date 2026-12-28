use super::super::super::support::changed_build_parts;
use super::super::support::selected_native_with_bounds;
use super::{open, open_with_clock, selected_native};
use crate::support::Workspace;
use precision_clock::{Clock, ManualClock};
use precision_journal::NamespaceState;
use precision_operations::{InvocationState, NativeProducerError, OperationError};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use std::sync::{Arc, atomic::AtomicUsize};

#[test]
fn earlier_typed_stop_prevents_recompute_callbacks_and_publication() {
    let workspace = Workspace::new();
    let (operations, _, _) = selected_native(&workspace);
    let before = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        let result = operations.recompute_selected_with::<(), ()>(
            |_| panic!("stopped initialization"),
            |_, _, _, _, _| panic!("stopped item admission"),
            |_, _, _| panic!("stopped projection"),
            |_, _, _| panic!("stopped completion"),
        );
        assert!(matches!(result, Ok(std::ops::ControlFlow::Break(()))));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(stopped, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    let after = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    assert_eq!(after, before);
}

#[test]
fn initialization_stop_prevents_recompute_callbacks_and_publication() {
    let workspace = Workspace::new();
    let (operations, _, _) = selected_native(&workspace);
    let before = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
        let result = operations.recompute_selected_with::<(), ()>(
            |_| {
                assert_eq!(capture.capture(), Ok(true));
                Err(precision_operations::OperationError::ConflictRequiresHuman)
            },
            |_, _, _, _, _| panic!("stopped item admission"),
            |_, _, _| panic!("stopped projection"),
            |_, _, _| panic!("stopped completion"),
        );
        assert!(matches!(result, Ok(std::ops::ControlFlow::Break(()))));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(stopped, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    let after = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    assert_eq!(after, before);
}

#[test]
fn callback_protocol_failure_precedes_recompute_effects() {
    use precision_wire_model::{NodeVisitor, ProjectionError, WireNode, WireValue, project};
    use std::ops::ControlFlow;

    #[derive(Debug)]
    struct Empty;
    impl WireValue for Empty {
        fn visit_root(&self, _: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }
    #[derive(Debug)]
    struct Enclosing;
    impl WireValue for Enclosing {
        fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
            visitor(WireNode::Null)
        }
    }

    let workspace = Workspace::new();
    let (operations, _, _) = selected_native(&workspace);
    drop(operations);
    let operations = open(
        &workspace,
        changed_build_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let before = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    for during_admission in [false, true] {
        let fail = || {
            assert_eq!(
                project(&Empty, &mut |_| ControlFlow::Continue(())),
                Err(ProjectionError::ZeroRoot)
            );
            Err(precision_operations::OperationError::ConflictRequiresHuman)
        };
        let outer = project(&Enclosing, &mut |_| {
            let outcome = operations.recompute_selected_with::<(), ()>(
                |_| if during_admission { Ok(()) } else { fail() },
                |_, _, _, _, _| {
                    if during_admission {
                        fail()
                    } else {
                        panic!("protocol failure prevents admission")
                    }
                },
                |_, _, _| panic!("protocol failure prevents projection"),
                |_, _, _| panic!("protocol failure prevents completion"),
            );
            assert!(matches!(
                outcome,
                Err(precision_operations::OperationError::Journal(_))
            ));
            ControlFlow::Break(())
        });
        assert_eq!(outer, Err(ProjectionError::ZeroRoot));
    }
    let after = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    assert_eq!(after, before);
}

#[test]
fn item_admission_stop_prevents_projection_and_publication() {
    let workspace = Workspace::new();
    let (operations, _, _) = selected_native(&workspace);
    drop(operations);
    let operations = open(
        &workspace,
        changed_build_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let before = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
        let result = operations.recompute_selected_with::<(), ()>(
            |_| Ok(()),
            |_, _, _, _, _| {
                assert_eq!(capture.capture(), Ok(true));
                Ok(())
            },
            |_, _, _| panic!("stopped projection"),
            |_, _, _| panic!("stopped completion"),
        );
        assert!(matches!(result, Ok(std::ops::ControlFlow::Break(()))));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(stopped, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    let after = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    assert_eq!(after, before);
}

#[test]
fn projection_stop_prevents_publication_and_completion() {
    let workspace = Workspace::new();
    let (operations, _, _) = selected_native(&workspace);
    drop(operations);
    let operations = open(
        &workspace,
        changed_build_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let before = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
        let result = operations.recompute_selected_with::<(), ()>(
            |_| Ok(()),
            |_, _, _, _, _| Ok(()),
            |_, _, _| {
                assert_eq!(capture.capture(), Ok(true));
                Ok(std::ops::ControlFlow::Continue(()))
            },
            |_, _, _| panic!("stopped completion"),
        );
        assert!(matches!(result, Ok(std::ops::ControlFlow::Break(()))));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(stopped, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    let after = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    assert_eq!(after, before);
}

#[test]
fn direct_production_projection_stop_prevents_publication() {
    let workspace = Workspace::new();
    let (operations, input, _) = selected_native(&workspace);
    let before = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
        let result = operations.produce_native_with(input, &[], 4, |_, _| {
            assert_eq!(capture.capture(), Ok(true));
            Err::<std::ops::ControlFlow<(), ()>, _>(
                precision_operations::OperationError::ConflictRequiresHuman,
            )
        });
        assert!(matches!(result, Ok(std::ops::ControlFlow::Break(()))));
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(stopped, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
    let after = operations
        .project()
        .journal()
        .with_store_read_for_tests(precision_fixtures::read_table_rows)
        .unwrap();
    assert_eq!(after, before);
    let in_flight = operations
        .project()
        .root()
        .join(precision_project::constants::LOCAL_STATE_DIRECTORY)
        .join(precision_operations::constants::IN_FLIGHT_FILE_NAME);
    assert!(!in_flight.exists());
}

#[test]
fn stale_candidate_neither_inserts_its_cache_nor_evicts_the_existing_row() {
    use precision_journal::{CacheWriteOutcome, PublicationOutcome};
    use precision_operations::{NativeCachePreparation, StaticCacheOutcome};

    let workspace = Workspace::new();
    let bounds = ResourceBounds::builder().derived_cache_count(1).build();
    let clock = Arc::new(ManualClock::new());
    let (operations, input, namespace) =
        selected_native_with_bounds(&workspace, bounds, clock.clone());
    drop(operations);
    let operations = open_with_clock(
        &workspace,
        changed_build_parts(&Arc::new(AtomicUsize::new(0))),
        bounds,
        clock,
    );
    let read_tables = || {
        operations
            .project()
            .journal()
            .with_store_read_for_tests(precision_fixtures::read_table_rows)
    };
    let initial = read_tables().unwrap();
    assert_eq!(
        initial[precision_journal::constants::CACHE_RESULTS_TABLE.as_str()].len(),
        1
    );
    assert_eq!(
        initial[precision_journal::constants::CACHE_STAMPS_TABLE.as_str()].len(),
        1
    );
    let mut after_edit = None;
    let mut attempts = 0;
    let outcome = operations
        .recompute_selected_with(
            |_| Ok(()),
            |_, _, _, _, _| Ok(()),
            |prepared, _, _| {
                attempts += 1;
                assert_eq!(prepared.namespace, namespace);
                if attempts == 1 {
                    assert!(matches!(prepared.cache, NativeCachePreparation::Publish(_)));
                    operations
                        .rename_function(
                            crate::support::element(input, 0x0040_1000),
                            "changed_during_projection",
                            &crate::support::human("candidate-cache", "alice"),
                        )?
                        .continue_value()
                        .expect("rename completed");
                    after_edit = Some(read_tables()?);
                } else {
                    let actual = read_tables()?;
                    let expected = after_edit.as_ref().unwrap();
                    let changed: Vec<_> = actual
                        .keys()
                        .chain(expected.keys())
                        .filter(|name| actual.get(*name) != expected.get(*name))
                        .collect();
                    assert!(
                        actual == *expected,
                        "tables changed before retry: {changed:?}"
                    );
                    assert!(matches!(prepared.cache, NativeCachePreparation::Publish(_)));
                }
                Ok(std::ops::ControlFlow::Continue(()))
            },
            |batch, _, _| {
                let outcomes = batch.outcomes.unwrap();
                assert_eq!(outcomes.len(), 2);
                assert!(matches!(
                    outcomes[0].outcome.as_ref().unwrap().publication,
                    PublicationOutcome::Stale { .. }
                ));
                let first = outcomes[0].outcome.as_ref().unwrap();
                assert!(matches!(
                    (&first.publication, first.analysis.cache()),
                    (PublicationOutcome::Stale { revision }, StaticCacheOutcome::Published {
                        outcome: CacheWriteOutcome::CandidateViewChanged { current }, ..
                    }) if revision == current
                ));
                assert!(matches!(
                    outcomes[1].outcome.as_ref().unwrap().publication,
                    PublicationOutcome::Stored { .. }
                ));
            },
        )
        .unwrap();
    assert!(outcome.is_continue());
    assert_eq!(attempts, 2);
}

#[test]
fn changed_execution_view_refuses_before_analysis_and_preserves_the_new_view() {
    let workspace = Workspace::new();
    let (operations, input, namespace) = selected_native(&workspace);
    drop(operations);
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(
        &workspace,
        changed_build_parts(&calls),
        ResourceBounds::default(),
    );
    let before = crate::support::complete_status(&operations).unwrap();
    let mut edited = None;
    let outcome = operations
        .recompute_selected_with(
            |_| Ok(()),
            |_, _, _, _, _| {
                operations
                    .rename_function(
                        crate::support::element(input, 0x0040_1000),
                        "changed_before_execution",
                        &crate::support::human("tentative-view", "alice"),
                    )?
                    .continue_value()
                    .expect("rename completed");
                edited = Some(crate::support::complete_status(&operations)?);
                Ok(())
            },
            |_, _, _| -> Result<std::ops::ControlFlow<()>, precision_operations::OperationError> {
                panic!("stale execution cannot reach candidate projection")
            },
            |batch, _, _owner| {
                assert_eq!(batch.projections.len(), 0);
                let outcomes = batch.outcomes.unwrap();
                assert_eq!(outcomes.len(), 1);
                assert_eq!(outcomes[0].namespace, namespace);
                let conflict = super::refusal_assertions::cause::<
                    precision_journal::AnalysisRevisionConflict,
                >(outcomes[0].outcome.as_ref().unwrap_err());
                assert_eq!(conflict.expected, before.revision);
                assert_ne!(conflict.actual.canonical, before.revision.canonical);
            },
        )
        .unwrap();
    assert!(outcome.is_continue());
    let edited = edited.unwrap();
    let after = crate::support::complete_status(&operations).unwrap();
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(after.revision, edited.revision);
    assert_eq!(after.catalog, edited.catalog);
    assert_eq!(after.selected, edited.selected);
}

#[test]
fn selected_projection_precedes_publication_and_completion_retains_its_budget() {
    let workspace = Workspace::new();
    let (operations, _, namespace) = selected_native(&workspace);
    drop(operations);
    let bounds = ResourceBounds::default();
    let whole_limit = usize::try_from(bounds.limit(ResourceBound::PassMemory)).unwrap();
    let operations = open(
        &workspace,
        changed_build_parts(&Arc::new(AtomicUsize::new(0))),
        bounds,
    );
    let before = crate::support::complete_status(&operations).unwrap();
    let mut prepared_view = None;
    let prepaid = std::cell::RefCell::new(None);
    let outcome = operations
        .recompute_selected_with(
            |budget| {
                let text = budget
                    .reserve_payload(5)
                    .map_err(NativeProducerError::from)?
                    .into_text()
                    .map_err(NativeProducerError::from)?;
                *prepaid.borrow_mut() = Some(text);
                Ok(())
            },
            |_, _, _, _, _| Ok(()),
            |prepared, _, budget| {
                assert_eq!(prepared.namespace, namespace);
                assert_ne!(prepared.report.functions.len(), 0);
                let during = crate::support::complete_status(&operations)?;
                assert_eq!(during.selected, before.selected);
                assert_eq!(during.revision, before.revision);
                assert_eq!(during.catalog, before.catalog);
                assert!(matches!(
                    during.invocations[0].state,
                    InvocationState::Invoking
                ));
                prepared_view = Some(prepared.read_revision);
                budget
                    .charge_payload(1)
                    .map_err(NativeProducerError::from)?;
                Ok(std::ops::ControlFlow::Continue((
                    prepared.namespace,
                    prepared.read_revision,
                )))
            },
            |batch, budget, owner| {
                let completed = batch.outcomes.unwrap();
                assert_eq!(completed.len(), 1);
                let produced = completed[0].outcome.as_ref().unwrap();
                assert_eq!(
                    batch.projections,
                    [(produced.namespace, produced.read_revision)]
                );
                assert!(budget.check_payload(whole_limit).is_err());
                let mut text = prepaid.borrow_mut().take().unwrap();
                text.append("done!").unwrap();
                assert_eq!(owner.complete_text(text).unwrap(), "done!");
                assert!(matches!(
                    owner.validate_publication(),
                    Err(precision_resource_bounds::ResourceRunError::Resource(
                        precision_resource_bounds::ResourceBoundError::LimitReached {
                            bound: ResourceBound::PassMemory,
                            ..
                        }
                    ))
                ));
                assert_eq!(
                    crate::support::complete_status(&operations)
                        .unwrap()
                        .catalog
                        .namespaces[&namespace]
                        .state()
                        .clone(),
                    NamespaceState::Current
                );
                // Completion may reenter coordination after the original turn is released.
                assert_eq!(
                    operations
                        .recompute_selected()
                        .unwrap()
                        .continue_value()
                        .expect("recompute completed")
                        .len(),
                    0
                );
            },
        )
        .unwrap();
    assert!(outcome.is_continue());
    let after = crate::support::complete_status(&operations).unwrap();
    assert_eq!(after.invocations[0].revision, prepared_view.unwrap());
    assert_eq!(after.selected, before.selected);
    assert_eq!(after.revision.canonical, before.revision.canonical);
}

/// The refusal of the projection names the time budget when it expired, the pass memory otherwise.
fn assert_refusal_cause(refused: &OperationError, expired: bool) {
    if expired {
        let kind =
            super::refusal_assertions::cause::<precision_pass_host::PassFailureKind>(refused);
        assert!(matches!(
            kind,
            precision_pass_host::PassFailureKind::BudgetExceeded { budget, .. }
                if *budget == std::time::Duration::from_millis(500)
        ));
    } else {
        let bound = super::refusal_assertions::cause::<precision_resource_bounds::ResourceBoundError>(
            refused,
        );
        assert!(matches!(
            bound,
            precision_resource_bounds::ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                ..
            }
        ));
    }
}

#[test]
fn rejected_selected_projection_has_no_publication_or_success_projection() {
    for expired in [false, true] {
        let workspace = Workspace::new();
        let bounds = ResourceBounds::builder().pass_time_budget_ms(500).build();
        let whole_limit = usize::try_from(bounds.limit(ResourceBound::PassMemory)).unwrap();
        let clock = Arc::new(ManualClock::new());
        let (operations, _, namespace) =
            selected_native_with_bounds(&workspace, bounds, Arc::clone(&clock) as Arc<dyn Clock>);
        drop(operations);
        let operations = open_with_clock(
            &workspace,
            changed_build_parts(&Arc::new(AtomicUsize::new(0))),
            bounds,
            Arc::clone(&clock) as Arc<dyn Clock>,
        );
        let before = crate::support::complete_status(&operations).unwrap();
        let mut prepared_view = None;
        let outcome = operations
            .recompute_selected_with(
                |_| Ok(()),
                |_, _, _, _, _| Ok(()),
                |prepared, _, budget| {
                    prepared_view = Some(prepared.read_revision);
                    if expired {
                        clock.advance(bounds.pass_time_budget());
                        Ok(std::ops::ControlFlow::Continue(()))
                    } else {
                        budget
                            .charge_payload(whole_limit)
                            .map_err(NativeProducerError::from)?;
                        Ok(std::ops::ControlFlow::Continue(()))
                    }
                },
                |batch, budget, _owner| {
                    let completed = match batch.outcomes {
                        Ok(completed) => {
                            assert!(!expired);
                            completed
                        }
                        Err(failure) => {
                            assert!(expired);
                            failure.completed
                        }
                    };
                    assert_eq!(completed.len(), 1);
                    let refused = completed[0].outcome.as_ref().unwrap_err();
                    assert_refusal_cause(refused, expired);
                    assert_eq!(batch.projections, []);
                    if expired {
                        assert!(budget.checkpoint().is_err());
                    }
                },
            )
            .unwrap();
        assert!(outcome.is_continue());
        let after = crate::support::complete_status(&operations).unwrap();
        assert_eq!(after.selected, before.selected);
        assert_eq!(after.revision, before.revision);
        assert_eq!(after.catalog, before.catalog);
        assert_same_retained_content(
            &before.catalog.namespaces[&namespace],
            &after.catalog.namespaces[&namespace],
        );
        assert_eq!(after.invocations[0].revision, prepared_view.unwrap());
        assert!(matches!(
            after.invocations[0].state,
            InvocationState::Refused { .. }
        ));
        assert_eq!(
            operations
                .recompute_selected()
                .unwrap()
                .continue_value()
                .expect("recompute completed")
                .len(),
            1
        );
        assert_eq!(
            crate::support::complete_status(&operations)
                .unwrap()
                .catalog
                .namespaces[&namespace]
                .state()
                .clone(),
            NamespaceState::Current
        );
    }
}

/// The retained scope keeps its claims, its reads, its read view and its qualification.
fn assert_same_retained_content(
    prior: &precision_journal::CatalogNamespace,
    retained: &precision_journal::CatalogNamespace,
) {
    assert_eq!(
        retained.claims().unwrap_or_default(),
        prior.claims().unwrap_or_default()
    );
    assert_eq!(retained.reads().unwrap(), prior.reads().unwrap());
    assert_eq!(retained.read_revision(), prior.read_revision());
    assert_eq!(retained.qualification(), prior.qualification());
}
