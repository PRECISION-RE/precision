use std::cell::Cell;
use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_project_format::{EmissionMode, HashSink, emit_scoped, encode_record};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{Store, StoreRead, StoreWriter};

use super::super::control::NamespaceControl;
use super::super::location::EditionLocation;
use super::super::tests::resolved_fixture::{Fixture, fixture};
use super::with_metadata_source;
use crate::{JournalError, NamespaceSource, NamespaceState, PendingCause};

#[test]
fn verified_drift_keeps_the_original_checkpoint_ahead_of_recognition_admission() {
    let fixture = fixture(0, false);
    let reader = fixture.store.read().unwrap();
    let original = reader
        .get(
            fixture.tables.namespaces().unwrap(),
            fixture.observed.namespace.identity_ref().digest(),
        )
        .unwrap()
        .unwrap();
    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    let memory = ScopedMemory::new(&bounds);
    let checked = super::super::control::verified_metadata::visit_drift(
        &original,
        &memory,
        &|| {
            Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 31,
                    attempted: 32,
                },
            ))
        },
        &mut |_, _| -> Result<ControlFlow<()>, std::convert::Infallible> {
            panic!("the refused checkpoint must precede control delivery")
        },
    );
    assert!(matches!(
        checked,
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 31,
                attempted: 32
            },
        ))
    ));
    assert_eq!(memory.retained_bytes(), 0);
}

/// Digests of the stored control, production and attestation, the production being longer than `pass_memory`.
fn stored_digests(
    reader: &dyn StoreRead,
    fixture: &Fixture,
    location: EditionLocation,
    pass_memory: u64,
) -> [InputIdentity; 3] {
    let namespaces = fixture.tables.namespaces().unwrap();
    let control = reader
        .get(namespaces, location.namespace.identity().digest())
        .unwrap()
        .unwrap();
    let production = reader.get(namespaces, &location.key()).unwrap().unwrap();
    let attestation = reader
        .get(fixture.tables.attestations().unwrap(), &location.key())
        .unwrap()
        .unwrap();
    assert!(production.len() as u64 > pass_memory);
    [&control, &production, &attestation].map(|bytes| InputIdentity::of_content(bytes))
}

#[test]
fn both_roles_visit_their_complete_original_metadata_inside_the_same_retained_account() {
    let fixture = fixture(3000, false);
    let bounds = ResourceBounds::builder().pass_memory_bytes(16_384).build();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let namespace = fixture.observed.namespace;
    let mut production_digests = Vec::new();
    let mut attestation_digests = Vec::new();
    for writing in [false, true] {
        let reader: Box<dyn StoreRead> = if writing {
            Box::new(fixture.store.write().unwrap())
        } else {
            Box::new(fixture.store.read().unwrap())
        };
        for (role, location) in [
            (NamespaceSource::Observed, fixture.observed),
            (NamespaceSource::Confirmed, fixture.confirmed),
        ] {
            let expected = stored_digests(
                &*reader,
                &fixture,
                location,
                bounds.limit(ResourceBound::PassMemory),
            );
            let mut observed = [None; 3];
            let checkpoints = Cell::new(0);
            let outcome = with_metadata_source(
                &*reader,
                &fixture.tables,
                &namespace,
                role,
                &memory,
                &|| {
                    checkpoints.set(checkpoints.get() + 1);
                    Ok(())
                },
                |source, checkpoint| {
                    assert_eq!(source.namespace(), namespace);
                    assert_eq!(source.source(), role);
                    assert!(source.available());
                    assert!(checkpoints.get() > 0);
                    let before_rows = checkpoints.get();
                    let retained = memory.retained_bytes();
                    assert!(retained > 32);
                    let mut digest =
                        |position,
                         context: &precision_wire_model::SourceContext<'_>,
                         value: &dyn precision_wire_model::WireValue| {
                            record_metadata_digest(&memory, &mut observed, position, context, value)
                        };
                    let ControlFlow::Continue(control) = source
                        .visit_control(checkpoint, |context, value| digest(0, context, value))?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    control?;
                    let ControlFlow::Continue(production) = source
                        .visit_production(checkpoint, |context, value| digest(1, context, value))?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    production.unwrap()?;
                    let ControlFlow::Continue(attestation) = source
                        .visit_attestation(checkpoint, |context, value| {
                            digest(2, context, value)
                        })?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    attestation.unwrap()?;
                    assert_eq!(memory.retained_bytes(), retained);
                    assert!(checkpoints.get() > before_rows);
                    Ok::<_, JournalError>(ControlFlow::Continue(()))
                },
            )
            .unwrap();
            assert!(
                matches!(outcome, ControlFlow::Continue(Ok(()))),
                "{role:?}, writer={writing}: {outcome:?}, delivered control/production/attestation={:?}",
                observed.map(|digest| digest.is_some()),
            );
            assert_eq!(observed, expected.map(Some));
            assert_eq!(memory.retained_bytes(), 32);
            production_digests.push(observed[1].unwrap());
            attestation_digests.push(observed[2].unwrap());
        }
    }
    assert_ne!(production_digests[0], production_digests[1]);
    assert_ne!(attestation_digests[0], attestation_digests[1]);
    assert_eq!(&production_digests[..2], &production_digests[2..]);
    assert_eq!(&attestation_digests[..2], &attestation_digests[2..]);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

fn record_metadata_digest(
    memory: &ScopedMemory<'_, ResourceBounds>,
    observed: &mut [Option<InputIdentity>; 3],
    position: usize,
    context: &precision_wire_model::SourceContext<'_>,
    value: &dyn precision_wire_model::WireValue,
) -> Result<ControlFlow<()>, JournalError> {
    let before = memory.retained_bytes();
    let _source_grant = context.reserve(1, 1).unwrap();
    assert_eq!(memory.retained_bytes(), before + 1);
    let _hash = memory.reserve(size_of::<HashSink>() as u64).unwrap();
    let mut sink = HashSink::new();
    match emit_scoped(value, EmissionMode::Record, &mut sink) {
        Ok(()) => {}
        Err(precision_project_format::EmissionError::Stopped) => {
            return Ok(ControlFlow::Break(()));
        }
        Err(cause) => return Err(JournalError::Emission(cause)),
    }
    observed[position] = Some(sink.finish());
    Ok::<_, JournalError>(ControlFlow::Continue(()))
}

#[test]
fn unavailable_confirmed_metadata_has_control_but_no_invented_production_or_attestation() {
    let fixture = fixture(0, false);
    let namespace = fixture.observed.namespace;
    let control = NamespaceControl {
        observed: fixture.observed.edition,
        confirmed: None,
        state: NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired,
        },
    };
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            namespace.identity().digest(),
            &encode_record(&control).unwrap(),
        )
        .unwrap();
    writer.commit().unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let reader = fixture.store.read().unwrap();
    let mut control_visits = 0;
    let mut production_visits = 0;
    let outcome = with_metadata_source(
        &reader,
        &fixture.tables,
        &namespace,
        NamespaceSource::Confirmed,
        &memory,
        &|| Ok(()),
        |source, checkpoint| {
            assert!(!source.available());
            let ControlFlow::Continue(control) = source.visit_control(checkpoint, |_, _| {
                control_visits += 1;
                Ok::<_, JournalError>(ControlFlow::Continue(()))
            })?
            else {
                return Ok(ControlFlow::Break(()));
            };
            control?;
            assert!(matches!(
                source.visit_production(checkpoint, |_, _| {
                    production_visits += 1;
                    Ok::<_, JournalError>(ControlFlow::Continue(()))
                })?,
                ControlFlow::Continue(None)
            ));
            assert!(matches!(
                source.visit_attestation(checkpoint, |_, _| {
                    production_visits += 1;
                    Ok::<_, JournalError>(ControlFlow::Continue(()))
                })?,
                ControlFlow::Continue(None)
            ));
            Ok::<_, JournalError>(ControlFlow::Continue(()))
        },
    )
    .unwrap();
    assert!(matches!(outcome, ControlFlow::Continue(Ok(()))));
    assert_eq!(control_visits, 1);
    assert_eq!(production_visits, 0);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn original_checkpoint_and_consumer_causes_release_only_their_own_reservations() {
    let fixture = fixture(0, false);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let reader = fixture.store.read().unwrap();
    for stop_after_row in [false, true] {
        let armed = Cell::new(false);
        let visits = Cell::new(0);
        let result = with_metadata_source(
            &reader,
            &fixture.tables,
            &fixture.observed.namespace,
            NamespaceSource::Confirmed,
            &memory,
            &|| {
                if armed.get() {
                    return Err(deadline());
                }
                Ok(())
            },
            |source, checkpoint| {
                armed.set(!stop_after_row);
                let ControlFlow::Continue(production) =
                    source.visit_production(checkpoint, |_, _| {
                        visits.set(visits.get() + 1);
                        armed.set(true);
                        Ok::<_, JournalError>(ControlFlow::Continue(()))
                    })?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                production.unwrap()?;
                Ok::<_, JournalError>(ControlFlow::Continue(()))
            },
        );
        let failure = match result {
            Err(cause) | Ok(ControlFlow::Continue(Err(cause))) => cause,
            Ok(ControlFlow::Continue(Ok(()))) => panic!("deadline was ignored"),
            Ok(ControlFlow::Break(())) => panic!("deadline became a neutral stop"),
        };
        assert!(matches!(
            failure,
            JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 7,
                attempted: 8,
            })
        ));
        assert_eq!(visits.get(), usize::from(stop_after_row));
        assert_eq!(memory.retained_bytes(), 32);
    }
    let armed = Cell::new(false);
    let result = with_metadata_source(
        &reader,
        &fixture.tables,
        &fixture.observed.namespace,
        NamespaceSource::Observed,
        &memory,
        &|| if armed.get() { Err(deadline()) } else { Ok(()) },
        |source, checkpoint| {
            let ControlFlow::Continue(control) = source.visit_control(checkpoint, |_, _| {
                armed.set(true);
                Err::<ControlFlow<()>, _>(JournalError::NamespaceRouteMissing)
            })?
            else {
                return Ok(ControlFlow::Break(()));
            };
            control?;
            Ok::<_, JournalError>(ControlFlow::Continue(()))
        },
    )
    .unwrap();
    assert!(matches!(
        result,
        ControlFlow::Continue(Err(JournalError::NamespaceRouteMissing))
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn lowered_original_memory_refuses_before_consumption_and_raised_memory_makes_progress() {
    let fixture = fixture(0, false);
    let reader = fixture.store.read().unwrap();
    for limit in [0, 64, 16_384] {
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let mut consumed = false;
        let result = with_metadata_source(
            &reader,
            &fixture.tables,
            &fixture.observed.namespace,
            NamespaceSource::Observed,
            &memory,
            &|| Ok(()),
            |_, _| {
                consumed = true;
                Ok::<_, JournalError>(ControlFlow::Continue(()))
            },
        );
        assert_eq!(consumed, limit == 16_384);
        if limit == 16_384 {
            assert!(matches!(result.unwrap(), ControlFlow::Continue(Ok(()))));
        } else {
            assert!(result.is_err());
        }
        assert_eq!(memory.retained_bytes(), 0);
    }
}

fn deadline() -> JournalError {
    JournalError::ResourceAdmission(ResourceBoundError::LimitReached {
        bound: ResourceBound::PassTimeBudget,
        limit: 7,
        attempted: 8,
    })
}
