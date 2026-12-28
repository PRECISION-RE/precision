//! A charged source pass admits the scratch its models reserve, records the typed refusal, and returns every byte.
#![forbid(unsafe_code)]
#![cfg(test)]

use precision_binary_model::InputIdentity;
use precision_claims::{ReadCertificate, ReadObservation, ReadSelector};
use precision_project_format::{ModelSourceError, SourceDocument, SourceError};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_wire_model::{
    ModelVisitor, Projection, SourceConstruction, SourceContext, SourceModel, SourceNode,
};
use std::cell::Cell;
use std::convert::Infallible;
use std::ops::ControlFlow;

#[path = "support/recording_admission.rs"]
mod recording_admission;

const COUNT: u64 = 2;
const SIZE: u64 = 8;
const GRANT: u64 = COUNT * SIZE;

/// A stored text and the check its semantic rejection passes.
type RejectionCase<'case> = (&'case [u8], fn(&precision_abi::StorageError) -> bool);

#[test]
fn constructed_value_storage_reports_semantic_rejection_for_zero_width() {
    use precision_abi::ValueStorage;
    use precision_wire_model::SourceFailureClass;

    struct ConstructedStorage;

    impl SourceModel for ConstructedStorage {
        type Error = <ValueStorage as SourceModel>::Error;

        fn visit_source_failure_diagnostics(
            source: &mut Self::Error,
            visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
        ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
        {
            ValueStorage::visit_source_failure_diagnostics(source, visitor)
        }

        fn with_source(
            operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
            source: SourceNode<'_>,
            visitor: &mut ModelVisitor<'_>,
        ) -> Result<Projection, Self::Error> {
            let ControlFlow::Continue(value) = ValueStorage::construct_direct(operation, source)?
            else {
                return Ok(Projection::Stopped);
            };
            Ok(visitor(&value).into())
        }
    }

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"{"size":"0","pieces":[]}"#, &memory).unwrap();
    let refusal = document.with_model::<ConstructedStorage, Infallible>(&mut |_| {
        panic!("invalid storage reached visitor")
    });
    let Err(ModelSourceError::Domain { source: failure }) = refusal else {
        panic!("zero-width storage must return its domain error: {refusal:?}");
    };
    assert_eq!(
        ValueStorage::classify_source_failure(&failure),
        SourceFailureClass::SemanticRejection
    );

    let cases: &[RejectionCase<'_>] = &[
        (br#"{"size":"64","pieces":[{"value_offset":"128","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"16","size":"8"}}},{"value_offset":"0","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"0","size":"8"}}}]}"#, |error| matches!(error, precision_abi::StorageError::OutsideValue { offset, .. } if offset.get() == 128)),
        (br#"{"size":"64","pieces":[{"value_offset":"16","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"0","size":"8"}}},{"value_offset":"0","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"0","size":"8"}}}]}"#, |error| matches!(error, precision_abi::StorageError::OverlappingLocations { .. })),
        (br#"{"size":"64","pieces":[{"value_offset":"0","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"0","size":"16"}}},{"value_offset":"32","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"16","size":"8"}}},{"value_offset":"8","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"24","size":"8"}}}]}"#, |error| matches!(error, precision_abi::StorageError::OverlappingValuePieces { first, second } if first.get() == 0 && second.get() == 8)),
    ];
    for (bytes, expected) in cases {
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        for refusal in [
            document.with_model::<ConstructedStorage, Infallible>(&mut |_| {
                panic!("invalid storage reached visitor")
            }),
            document.with_model::<ValueStorage, Infallible>(&mut |_| {
                panic!("invalid storage reached visitor")
            }),
        ] {
            let Err(ModelSourceError::Domain { source }) = refusal else {
                panic!("invalid storage must preserve its domain cause: {refusal:?}");
            };
            let actual = std::error::Error::source(&source)
                .and_then(|cause| cause.downcast_ref::<precision_abi::StorageError>());
            assert!(
                actual.is_some_and(expected),
                "unexpected storage cause: {source:?}"
            );
        }
    }
    let duplicate = br#"{"size":"64","pieces":[{"value_offset":"0","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"0","size":"8"}}},{"value_offset":"0","location":{"kind":"register","slice":{"register":{"bank":"general","register":"Eax"},"offset":"0","size":"8"}}}]}"#;
    let document = SourceDocument::parse(duplicate, &memory).unwrap();
    for refusal in [
        document.with_model::<ConstructedStorage, Infallible>(&mut |_| {
            panic!("noncanonical storage reached visitor")
        }),
        document.with_model::<ValueStorage, Infallible>(&mut |_| {
            panic!("noncanonical storage reached visitor")
        }),
    ] {
        let Err(ModelSourceError::Domain { source }) = refusal else {
            panic!("duplicate pieces must preserve the canonical order cause: {refusal:?}");
        };
        assert!(
            std::error::Error::source(&source).is_some_and(
                <dyn std::error::Error>::is::<precision_wire_model::CanonicalSequenceError>
            ),
            "unexpected duplicate cause: {source:?}"
        );
    }
}

#[test]
fn streamed_value_storage_validation_reports_its_semantic_rejection() {
    use precision_abi::ValueStorage;
    use precision_wire_model::SourceFailureClass;

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(br#"{"size":"0","pieces":[]}"#, &memory).unwrap();
    let refusal = document
        .with_model::<ValueStorage, Infallible>(&mut |_| panic!("invalid storage reached visitor"));
    let Err(ModelSourceError::Domain { source: failure }) = refusal else {
        panic!("zero-width storage must return its model error: {refusal:?}");
    };
    assert_eq!(
        ValueStorage::classify_source_failure(&failure),
        SourceFailureClass::SemanticRejection
    );
}

#[derive(Debug)]
enum ReserveError {
    Shape,
    Scratch,
}

impl std::fmt::Display for ReserveError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("reserving model refused")
    }
}

impl std::error::Error for ReserveError {}

/// Reserves `COUNT` elements of `SIZE` bytes for the duration of one delivered value.
struct Reserving;

impl SourceModel for Reserving {
    type Error = ReserveError;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        _visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            ReserveError::Shape | ReserveError::Scratch => Ok(ControlFlow::Continue(())),
        }
    }

    fn with_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        if !matches!(source, SourceNode::Text(_)) {
            return operation
                .fail(ReserveError::Shape)
                .map(|_| Projection::Stopped);
        }
        let _grant = operation
            .context()
            .reserve(COUNT, SIZE)
            .map_err(|_| ReserveError::Scratch)?;
        Ok(visitor(&7_u8).into())
    }
}

/// Constructs the sequence as an owned vector through the pass context, then delivers its length.
struct Collecting;

impl SourceModel for Collecting {
    type Error = precision_wire_model::SequenceModelError<<u8 as SourceModel>::Error>;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Vec<u8> as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(values) =
            <Vec<u8> as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        let length = u8::try_from(values.len()).unwrap_or(u8::MAX);
        Ok(visitor(&length).into())
    }
}

/// Constructs a read certificate through the pass context and delivers a fixed marker.
struct Certifying;

impl SourceModel for Certifying {
    type Error = <ReadCertificate as SourceModel>::Error;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        ReadCertificate::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(_certificate) =
            <ReadCertificate as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&7_u8).into())
    }
}

fn bounds_with_pass_memory(limit: u64) -> ResourceBounds {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, limit);
    bounds
}

#[derive(Debug)]
struct ReservingPass {
    delivered: Option<u64>,
    peak: u64,
    refused: Option<(u64, u64)>,
    outcome: Result<Projection, ModelSourceError<ResourceBoundError, ReserveError, Infallible>>,
}

fn reserving_pass(limit: u64) -> ReservingPass {
    let bounds = bounds_with_pass_memory(limit);
    let account = recording_admission::RecordingAdmission::new(&bounds);
    let memory = ScopedMemory::new(&account);
    let document = SourceDocument::parse(b"\"x\"", &memory).unwrap();
    let observed = Cell::new(None);
    let outcome = document.with_model::<Reserving, Infallible>(&mut |_| {
        observed.set(Some(memory.retained_bytes()));
        Ok(ControlFlow::Continue(()))
    });
    assert_eq!(memory.retained_bytes(), 0);
    ReservingPass {
        delivered: observed.get(),
        peak: account.peak(),
        refused: account.refused_reservation(),
        outcome,
    }
}

/// Capacity overlap and complete operation peak on the same original account.
fn construction_workspace<M: SourceModel>(input: &[u8], capacities: &[u64]) -> u64 {
    construction_workspace_with::<M>(input, capacities, &mut |_| Ok(ControlFlow::Continue(())))
}

fn construction_workspace_with<M: SourceModel>(
    input: &[u8],
    capacities: &[u64],
    visitor: &mut impl FnMut(
        &dyn precision_wire_model::WireValue,
    ) -> Result<ControlFlow<()>, Infallible>,
) -> u64 {
    let bounds = bounds_with_pass_memory(u64::MAX);
    let admission = recording_admission::RecordingAdmission::new(&bounds);
    let memory = ScopedMemory::new(&admission);
    let document = SourceDocument::parse(input, &memory).unwrap();
    let outcome = document.with_model::<M, Infallible>(visitor);
    assert!(outcome.is_ok(), "{outcome:?}");
    let mut preceding_capacity = 0;
    for capacity in capacities {
        let retained = admission
            .retained_before_source(*capacity)
            .expect("the original source account admits this capacity");
        assert!(retained >= preceding_capacity);
        assert!(admission.peak() >= retained + capacity);
        preceding_capacity = *capacity;
    }
    assert_eq!(memory.retained_bytes(), 0);
    admission.peak()
}

#[test]
fn an_admitted_grant_is_held_during_delivery_and_fully_returned() {
    let pass = reserving_pass(u64::MAX);
    assert!(matches!(pass.outcome, Ok(Projection::Completed)));
    let during = pass.delivered.unwrap();
    assert!(
        during >= GRANT,
        "the grant is retained while the value is delivered"
    );
}

#[test]
fn a_limit_exactly_at_the_observed_peak_admits_the_pass() {
    let reference = reserving_pass(u64::MAX);
    assert!(matches!(reference.outcome, Ok(Projection::Completed)));
    let limited = reserving_pass(reference.peak);
    assert!(
        matches!(limited.outcome, Ok(Projection::Completed)),
        "{limited:?}"
    );
    assert_eq!(limited.delivered, reference.delivered);
    assert_eq!(limited.peak, reference.peak);
    assert_eq!(limited.refused, None);
}

#[test]
fn a_limit_one_byte_below_the_observed_peak_records_the_typed_cause() {
    let reference = reserving_pass(u64::MAX);
    assert!(matches!(reference.outcome, Ok(Projection::Completed)));
    let limit = reference.peak - 1;
    let refused = reserving_pass(limit);
    match refused.outcome {
        Err(ModelSourceError::Source {
            source:
                SourceError::Admission { offset: 0, source }
                | SourceError::ScratchPreparation {
                    offset: 0,
                    source:
                        precision_project_format::ScratchReservationError::Detach(
                            precision_resource_bounds::MemoryDetachError::Admission(source),
                        ),
                },
        }) => {
            let ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: refused_limit,
                attempted,
            } = source
            else {
                panic!("typed pass-memory limit expected: {source:?}");
            };
            assert_eq!(refused_limit, limit);
            assert_eq!(attempted, reference.peak);
            let (retained, requested) = refused
                .refused
                .expect("first original refusal was recorded");
            assert_eq!(retained + requested, attempted);
        }
        other => panic!("typed scratch refusal expected, got {other:?}"),
    }
    assert_eq!(refused.delivered, None);
}

#[test]
fn a_panic_during_delivery_returns_the_grant_on_unwind() {
    let bounds = bounds_with_pass_memory(u64::MAX);
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(b"\"x\"", &memory).unwrap();
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = document
            .with_model::<Reserving, Infallible>(&mut |_| panic!("unwind through the grant"));
    }));
    assert!(unwound.is_err());
    assert_eq!(
        memory.retained_bytes(),
        0,
        "the grant is released on unwind"
    );
}

#[test]
fn a_sequence_within_its_first_capacity_needs_only_the_first_grant() {
    let input = b"[1,2,3,4]";
    let peak = construction_workspace::<Collecting>(input, &[4]);
    let bounds = bounds_with_pass_memory(peak);
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(input, &memory).unwrap();
    let outcome =
        document.with_model::<Collecting, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
    assert!(outcome.is_ok(), "{outcome:?}");
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn growing_past_the_first_capacity_holds_old_and_new_capacity_at_the_peak() {
    // Four bytes for the first capacity, then eight more reserved before the vector grows: twelve at the peak.
    let input = b"[1,2,3,4,5]";
    let peak = construction_workspace::<Collecting>(input, &[4, 8]);
    let bounds = bounds_with_pass_memory(peak);
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(input, &memory).unwrap();
    let outcome =
        document.with_model::<Collecting, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
    assert!(outcome.is_ok(), "{outcome:?}");
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn one_byte_below_the_growth_peak_refuses_with_the_typed_cause() {
    const ITEM_COUNT: usize = 257;
    const GROWTH_BYTES: u64 = (ITEM_COUNT.next_power_of_two() * size_of::<u8>()) as u64;
    let input = serde_json::to_vec(&vec![0u8; ITEM_COUNT]).unwrap();
    let calibration_bounds = bounds_with_pass_memory(u64::MAX);
    let admission = recording_admission::RecordingAdmission::new(&calibration_bounds);
    let calibration_memory = ScopedMemory::new(&admission);
    let document = SourceDocument::parse(&input, &calibration_memory).unwrap();
    let outcome =
        document.with_model::<Collecting, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
    assert!(outcome.is_ok(), "{outcome:?}");
    let previous = admission.retained_before_source(GROWTH_BYTES).unwrap();
    let peak = previous + GROWTH_BYTES;
    assert_eq!(calibration_memory.retained_bytes(), 0);
    let limit = peak - 1;
    let admission = recording_admission::RecordingAdmission::new(&calibration_bounds);
    admission.refuse_source_reservation(previous, GROWTH_BYTES);
    let memory = ScopedMemory::new(&admission);
    let document = SourceDocument::parse(&input, &memory).unwrap();
    let outcome = document.with_model::<Collecting, Infallible>(&mut |_| {
        panic!("refused vector growth reached the consumer")
    });
    match outcome {
        Err(ModelSourceError::Source {
            source:
                SourceError::Admission {
                    offset: 0,
                    source:
                        ResourceBoundError::LimitReached {
                            bound: ResourceBound::PassMemory,
                            limit: refused_limit,
                            attempted,
                        },
                },
        }) => {
            assert_eq!(refused_limit, limit);
            assert_eq!(attempted, peak);
        }
        other => panic!("typed growth refusal expected, got {other:?}"),
    }
    assert_eq!(
        admission.refused_reservation(),
        Some((previous, GROWTH_BYTES))
    );
    assert_eq!(
        memory.retained_bytes(),
        0,
        "a refused growth retains nothing"
    );
}

/// A certificate of `count` distinct observations in their own canonical order.
fn certificate_text(count: usize) -> Vec<u8> {
    let mut observations: Vec<ReadObservation> = (0..count)
        .map(|index| {
            ReadObservation::builder()
                .selector(ReadSelector::Policy)
                .witness(InputIdentity::of_content(&[
                    b'a' + u8::try_from(index).unwrap_or(0)
                ]))
                .build()
        })
        .collect();
    observations.sort();
    serde_json::to_vec(&observations).unwrap()
}

fn observation_size() -> u64 {
    u64::try_from(std::mem::size_of::<ReadObservation>()).unwrap()
}

/// Complete recorded workspace with both certificate capacity reservations retained at growth.
fn certificate_workspace(text: &[u8]) -> u64 {
    let size = observation_size();
    construction_workspace::<Certifying>(text, &[4 * size, 8 * size])
}

#[test]
fn a_certificate_grows_and_completes_at_the_full_workspace_peak() {
    let text = certificate_text(5);
    let size = observation_size();
    let calls = Cell::new(0);
    let mut visitor = |_: &dyn precision_wire_model::WireValue| {
        calls.set(calls.get() + 1);
        Ok(ControlFlow::Continue(()))
    };
    let workspace =
        construction_workspace_with::<Certifying>(&text, &[4 * size, 8 * size], &mut visitor);
    assert_eq!(calls.get(), 1);
    calls.set(0);
    let bounds = bounds_with_pass_memory(workspace);
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(&text, &memory).unwrap();
    let outcome = document.with_model::<Certifying, Infallible>(&mut visitor);
    assert!(outcome.is_ok(), "{outcome:?}");
    assert_eq!(calls.get(), 1);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_certificate_one_byte_below_its_complete_workspace_refuses_with_the_typed_cause() {
    let text = certificate_text(5);
    let peak = certificate_workspace(&text);
    let limit = peak - 1;
    let bounds = bounds_with_pass_memory(limit);
    let admission = recording_admission::RecordingAdmission::new(&bounds);
    let memory = ScopedMemory::new(&admission);
    let document = SourceDocument::parse(&text, &memory).unwrap();
    let outcome =
        document.with_model::<Certifying, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
    match outcome {
        Err(ModelSourceError::Source {
            source:
                SourceError::Admission {
                    offset: 0,
                    source:
                        ResourceBoundError::LimitReached {
                            bound: ResourceBound::PassMemory,
                            limit: refused_limit,
                            attempted,
                        },
                },
        }) => {
            assert_eq!(refused_limit, limit);
            assert_eq!(attempted, peak);
        }
        other => panic!("typed complete certificate refusal expected, got {other:?}"),
    }
    let (retained, requested) = admission.refused_reservation().unwrap();
    assert_eq!(retained + requested, peak);
    assert_eq!(
        memory.retained_bytes(),
        0,
        "a refused certificate retains nothing"
    );
}

#[test]
fn certificate_capacity_growth_refuses_exactly_one_byte_below_its_overlap() {
    let size = observation_size();
    let overlap = 32 + 12 * size;
    for limit in [overlap - 1, overlap] {
        let account = precision_fixtures::SourceScratchAccount::new(limit);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let mut input = serde_json::from_slice::<Vec<ReadObservation>>(&certificate_text(5))
            .unwrap()
            .into_iter();
        let mut values = Vec::new();
        let mut grant = None;
        for _ in 0..4 {
            precision_wire_model::push_charged(
                &context,
                &mut values,
                &mut grant,
                input.next().unwrap(),
            )
            .unwrap();
        }
        assert_eq!(values.len(), 4);
        assert_eq!(values.capacity(), 4);
        assert_eq!(account.retained(), 32 + 4 * size);
        let before = serde_json::to_vec(&values).unwrap();
        let outcome = precision_wire_model::push_charged(
            &context,
            &mut values,
            &mut grant,
            input.next().unwrap(),
        );
        if limit < overlap {
            assert_eq!(outcome, Err(precision_wire_model::ScratchRefusal));
            assert_eq!(account.refusal(), Some((32 + 4 * size, 8 * size)));
            assert_eq!(serde_json::to_vec(&values).unwrap(), before);
            assert_eq!(values.capacity(), 4);
            assert_eq!(account.retained(), 32 + 4 * size);
        } else {
            outcome.unwrap();
            assert_eq!(values.len(), 5);
            assert_eq!(values.capacity(), 8);
            assert_eq!(account.refusal(), None);
            assert_eq!(account.retained(), 32 + 8 * size);
        }
        drop(grant);
        assert_eq!(account.retained(), 32);
        drop(values);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}
