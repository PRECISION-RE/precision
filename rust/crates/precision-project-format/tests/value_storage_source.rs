//! Owned construction and borrowed projection preserve canonical storage, charged scratch and typed refusals.
#![cfg(test)]
#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::error::Error;
use std::ops::ControlFlow;
use std::panic::{AssertUnwindSafe, catch_unwind};

use precision_abi::{StorageError, StoragePiece, ValueStorage};
use precision_binary_model::{BitCount, X86Register, X86Register32};
use precision_project_format::{
    ByteSink, CompareSink, CountSink, EmissionError, EmissionMode, ModelSourceError,
    SourceDocument, SourceError, emit_scoped, encode_identity, encode_record,
};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_wire_model::{
    ModelVisitor, Projection, SourceConstruction, SourceModel, SourceNode, SourceShape,
    SourceShapeError,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

#[path = "support/recording_admission.rs"]
mod recording_admission;

#[derive(Debug, Serialize, Deserialize, WireModel, WireSource)]
#[serde(deny_unknown_fields)]
#[wire(view = StorageFieldsView)]
#[wire_source(error = StorageFieldsError, buffered_error = StorageFieldsBufferedError)]
struct StorageFields {
    size: BitCount,
    pieces: Vec<StoragePiece>,
}

/// Constructs the value storage through the pass context and delivers it.
struct Storing;

impl SourceModel for Storing {
    type Error = <ValueStorage as SourceModel>::Error;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        ValueStorage::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <ValueStorage as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

fn bounds_with_pass_memory(limit: u64) -> ResourceBounds {
    let mut bounds = ResourceBounds::default();
    bounds.set_limit(ResourceBound::PassMemory, limit);
    bounds
}

/// Canonical record from the explicit owned source entrance, or its first rendered refusal.
fn projected_record(text: &[u8]) -> Result<Vec<u8>, String> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(text, &memory).map_err(|error| format!("{error:?}"))?;
    let mut emitted = Vec::new();
    let outcome = document.with_model::<Storing, Infallible>(&mut |value| {
        let mut output = ByteSink::default();
        emit_scoped(value, EmissionMode::Record, &mut output).unwrap();
        emitted = output.into_bytes();
        Ok(ControlFlow::Continue(()))
    });
    assert_eq!(memory.retained_bytes(), 0);
    match outcome {
        Ok(Projection::Completed) => Ok(emitted),
        Ok(Projection::Stopped) => Err("projection stopped".to_owned()),
        Err(error) => Err(format!("{error:?}")),
    }
}

fn register_piece_of(name: &str, value_offset: u64, offset: u64, size: u64) -> serde_json::Value {
    serde_json::json!({
        "value_offset": value_offset.to_string(),
        "location": {
            "kind": "register",
            "slice": {
                "register": { "bank": "general", "register": name },
                "offset": offset.to_string(),
                "size": size.to_string(),
            }
        }
    })
}

fn register_piece(value_offset: u64, offset: u64, size: u64) -> serde_json::Value {
    register_piece_of("Eax", value_offset, offset, size)
}

fn stack_piece(value_offset: u64, byte_offset: i64) -> serde_json::Value {
    serde_json::json!({
        "value_offset": value_offset.to_string(),
        "location": {
            "kind": "stack",
            "location": { "offset": byte_offset.to_string(), "size": "32" }
        }
    })
}

fn value_text(size: u64, pieces: &[serde_json::Value]) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "size": size.to_string(), "pieces": pieces })).unwrap()
}

/// Five pieces of 32 value bits each, in distinct registers: disjoint, non-joinable, and no stack range.
fn five_register_pieces() -> Vec<serde_json::Value> {
    ["Eax", "Ecx", "Edx", "Ebx", "Esp"]
        .iter()
        .enumerate()
        .map(|(index, name)| register_piece_of(name, u64::try_from(index * 32).unwrap(), 0, 32))
        .collect()
}

/// Five stack pieces, one per 32 value bits, whose physical ranges are disjoint and not joinable.
fn five_stack_pieces() -> Vec<serde_json::Value> {
    (0..5)
        .map(|index| stack_piece(index * 32, i64::try_from(index * 8).unwrap()))
        .collect()
}

fn delivery_workspace<M: SourceModel>(text: &[u8]) -> u64 {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(text, &memory).unwrap();
    let mut delivered = None;
    let outcome = document.project(&mut |context, source| {
        let operation = precision_wire_model::ModelOperation::raw(context);
        M::with_source(&operation, source, &mut |_| {
            delivered = Some(memory.retained_bytes());
            ControlFlow::Continue(())
        })
        .unwrap()
        .into()
    });
    assert_eq!(outcome.unwrap(), Projection::Completed);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    delivered.unwrap()
}

/// The least pass-memory limit that admits the document, found by bisection over the monotone admission.
fn minimal_admitting_limit(text: &[u8]) -> u64 {
    let admits = |limit: u64| {
        let bounds = bounds_with_pass_memory(limit);
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(text, &memory).unwrap();
        let outcome =
            document.with_model::<Storing, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
        outcome.is_ok()
    };
    let (mut low, mut high) = (0_u64, 1_u64 << 20);
    assert!(admits(high), "the document is admitted with ample memory");
    while low < high {
        let middle = low + (high - low) / 2;
        if admits(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

#[test]
fn a_canonical_storage_streams_to_the_record_of_the_owned_value() {
    let owned = ValueStorage::builder()
        .size(BitCount::new(32))
        .pieces(vec![
            StoragePiece::builder()
                .value_offset(BitCount::new(0))
                .location(precision_abi::StorageLocation::Register {
                    slice: precision_abi::RegisterSlice::builder()
                        .register(X86Register::General {
                            register: X86Register32::Eax,
                        })
                        .offset(BitCount::new(0))
                        .size(BitCount::new(32))
                        .build()
                        .unwrap(),
                })
                .build(),
        ])
        .build()
        .unwrap();
    let text = serde_json::to_string(&owned).unwrap();
    assert_eq!(
        projected_record(text.as_bytes()),
        Ok(encode_record(&owned).unwrap())
    );
}

#[test]
fn pieces_out_of_canonical_order_are_refused_as_out_of_order() {
    let text = value_text(32, &[register_piece(16, 16, 16), register_piece(0, 0, 16)]);
    let error = projected_record(&text).unwrap_err();
    assert!(error.contains("Order"), "{error}");
}

#[test]
fn joinable_adjacent_pieces_are_refused_as_out_of_canonical_order() {
    let text = value_text(32, &[register_piece(0, 0, 16), register_piece(16, 16, 16)]);
    let error = projected_record(&text).unwrap_err();
    assert!(error.contains("Order"), "{error}");
}

#[test]
fn register_bits_shared_by_two_pieces_are_refused_as_a_location_overlap() {
    let text = value_text(32, &[register_piece(0, 0, 16), register_piece(16, 8, 16)]);
    let error = projected_record(&text).unwrap_err();
    assert!(error.contains("OverlappingLocations"), "{error}");
}

#[test]
fn both_storage_schemas_admit_at_their_complete_workspace_minima() {
    for pieces in [five_register_pieces(), five_stack_pieces()] {
        let text = value_text(160, &pieces);
        let limit = minimal_admitting_limit(&text);
        let bounds = bounds_with_pass_memory(limit);
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(&text, &memory).unwrap();
        let outcome =
            document.with_model::<Storing, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
        assert_eq!(outcome.unwrap(), Projection::Completed);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn the_minimal_limit_admits_the_stack_storage_and_releases_every_byte() {
    let text = value_text(160, &five_stack_pieces());
    let limit = minimal_admitting_limit(&text);
    let bounds = bounds_with_pass_memory(limit);
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(&text, &memory).unwrap();
    let outcome =
        document.with_model::<Storing, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
    assert!(outcome.is_ok(), "{outcome:?}");
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn one_byte_below_the_minimal_limit_refuses_with_the_typed_cause() {
    let text = value_text(160, &five_stack_pieces());
    let limit = minimal_admitting_limit(&text) - 1;
    let bounds = bounds_with_pass_memory(limit);
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(&text, &memory).unwrap();
    let outcome =
        document.with_model::<Storing, Infallible>(&mut |_| Ok(ControlFlow::Continue(())));
    match outcome {
        Err(ModelSourceError::Source {
            source:
                SourceError::Admission {
                    source:
                        ResourceBoundError::LimitReached {
                            bound: ResourceBound::PassMemory,
                            limit: refused_limit,
                            ..
                        },
                    ..
                },
        }) => assert_eq!(refused_limit, limit),
        other => panic!("typed pass-memory refusal expected, got {other:?}"),
    }
    assert_eq!(memory.retained_bytes(), 0);
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step under one account"
)]
#[test]
fn borrowed_register_storage_does_not_retain_the_complete_piece_list() {
    for (piece_count, step) in [(16, 2), (32, 1), (64, 1), (128, 1)] {
        let pieces = (0..piece_count)
            .map(|index| {
                let register = if piece_count == 128 {
                    match index % 4 {
                        0 => "Eax",
                        1 => "Ebx",
                        2 => "Ecx",
                        _ => "Edx",
                    }
                } else if piece_count >= 32 && index % 2 == 1 {
                    "Ebx"
                } else {
                    "Eax"
                };
                let register_bit = if piece_count == 128 {
                    index / 4
                } else if piece_count == 64 {
                    index / 2
                } else {
                    index * step
                };
                register_piece_of(register, index * step, register_bit, 1)
            })
            .collect::<Vec<_>>();
        let text = value_text(if piece_count >= 64 { piece_count } else { 32 }, &pieces);
        let owned = serde_json::from_slice::<ValueStorage>(&text).unwrap();
        let canonical = encode_record(&owned).unwrap();
        drop(owned);
        let refused_bounds = bounds_with_pass_memory(1024);
        let refused_memory = ScopedMemory::new(&refused_bounds);
        let refused_sibling = refused_memory.reserve(32).unwrap();
        let refused_document = SourceDocument::parse(&canonical, &refused_memory).unwrap();
        let refusal = refused_document
            .with_model::<ValueStorage, precision_project_format::EmissionError>(&mut |value| {
                emit_scoped(value, EmissionMode::Record, &mut CountSink::default())?;
                Ok(ControlFlow::Continue(()))
            });
        assert!(
            matches!(refusal, Err(ModelSourceError::Source {
        source: SourceError::Admission {
            source: ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit: 1024,
                attempted,
            },
            ..
        }
    }) if attempted > 1024),
            "{refusal:?}"
        );
        assert_eq!(refused_memory.retained_bytes(), 32);
        drop(refused_sibling);
        assert_eq!(refused_memory.retained_bytes(), 0);
        let bounds = bounds_with_pass_memory(16384);
        if piece_count == 128 {
            assert!(canonical.len() as u64 > bounds.limit(ResourceBound::PassMemory));
        }
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut calls = 0;
        let mut outcome = None;
        let allocations = allocation_counter::measure(|| {
            outcome = Some(project_counted_register_storage(
                &memory, &canonical, &mut calls,
            ));
        });
        let outcome = outcome.expect("strict allocation measurement ran");
        if outcome.is_err() {
            let admission = recording_admission::RecordingAdmission::tracing(&bounds);
            let tracing_memory = ScopedMemory::new(&admission);
            let _sibling = tracing_memory.reserve(32).unwrap();
            let observed = project_counted_register_storage(&tracing_memory, &canonical, &mut 0);
            eprintln!("same-ceiling storage trace: {observed:?}");

            let diagnostic_bounds = ResourceBounds::builder()
                .pass_memory_bytes(u64::MAX)
                .build();
            let physical_memory = ScopedMemory::new(&diagnostic_bounds);
            let _physical_sibling = physical_memory.reserve(32).unwrap();
            let mut physical_calls = 0;
            let mut physical_outcome = None;
            let physical = allocation_counter::measure(|| {
                physical_outcome = Some(project_counted_register_storage(
                    &physical_memory,
                    &canonical,
                    &mut physical_calls,
                ));
            });
            eprintln!(
                "ample storage physical diagnostic {physical_outcome:?}, {physical_calls} emission calls, {physical:?}"
            );

            let diagnostic_admission =
                recording_admission::RecordingAdmission::tracing(&diagnostic_bounds);
            let diagnostic_memory = ScopedMemory::new(&diagnostic_admission);
            let _sibling = diagnostic_memory.reserve(32).unwrap();
            let mut diagnostic_calls = 0;
            let complete = project_counted_register_storage(
                &diagnostic_memory,
                &canonical,
                &mut diagnostic_calls,
            );
            eprintln!(
                "diagnostic storage outcome {complete:?}, {diagnostic_calls} emission calls, peak {}",
                diagnostic_admission.peak()
            );
            diagnostic_admission.report_peak();
        }
        assert!(
            matches!(outcome, Ok(Projection::Completed)),
            "{piece_count} pieces, {calls} emission calls, {outcome:?}"
        );
        assert_eq!(calls, 1);
        assert!(
            allocations.bytes_max <= refused_bounds.limit(ResourceBound::PassMemory) - 32,
            "{allocations:?}"
        );
        assert_eq!(memory.retained_bytes(), 32);
        eprintln!(
            "storage_source_bytes={} heap_peak_bytes={}",
            canonical.len(),
            allocations.bytes_max
        );
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

fn project_counted_register_storage<A>(
    memory: &ScopedMemory<'_, A>,
    canonical: &[u8],
    calls: &mut usize,
) -> Result<
    Projection,
    ModelSourceError<ResourceBoundError, <ValueStorage as SourceModel>::Error, EmissionError>,
>
where
    A: precision_resource_bounds::ResourceAdmission<Error = ResourceBoundError> + ?Sized,
{
    let document = SourceDocument::parse(canonical, memory).unwrap();
    document.with_model::<ValueStorage, EmissionError>(&mut |value| {
        *calls += 1;
        let mut output = CompareSink::new(canonical);
        emit_scoped(value, EmissionMode::Record, &mut output)?;
        output.finish()?;
        Ok(ControlFlow::Continue(()))
    })
}

type StorageSourceError = <ValueStorage as SourceModel>::Error;

fn domain_refusal<Declared: SourceModel<Error = StorageSourceError>>(
    text: &[u8],
) -> StorageSourceError {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(text, &memory).unwrap();
    let outcome = document
        .with_model::<Declared, Infallible>(&mut |_| panic!("invalid storage reached its visitor"));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
    match outcome {
        Err(ModelSourceError::Domain { source }) => source,
        other => panic!("original model-owned failure expected, got {other:?}"),
    }
}

fn validated_storage_pair(text: &[u8]) -> [StorageError; 2] {
    let streamed = domain_refusal::<ValueStorage>(text);
    let StorageSourceError::ValidationStorage(streamed) = streamed else {
        panic!("streamed validation cause expected: {streamed:?}");
    };
    let owned = domain_refusal::<Storing>(text);
    let StorageSourceError::ConstructedStorage(owned) = owned else {
        panic!("owned construction cause expected: {owned:?}");
    };
    [streamed, owned]
}

#[test]
fn borrowed_storage_validates_fields_then_range_before_refusing_order() {
    let bad_fields = value_text(0, &[register_piece(0, 0, 1), serde_json::json!(false)]);
    for refusal in [
        domain_refusal::<ValueStorage>(&bad_fields),
        domain_refusal::<Storing>(&bad_fields),
    ] {
        assert!(matches!(refusal, StorageSourceError::Fields(_)));
        let mut cause: &dyn Error = &refusal;
        loop {
            if let Some(actual) = cause.downcast_ref::<SourceShapeError>() {
                assert_eq!(
                    *actual,
                    SourceShapeError::MismatchChoices {
                        expected: &[SourceShape::Object, SourceShape::Sequence],
                        found: SourceShape::Boolean,
                    }
                );
                break;
            }
            cause = cause.source().expect("the original field shape survives");
        }
    }
    let reversed = [register_piece(64, 0, 1), register_piece(0, 2, 1)];
    let zero = value_text(0, &reversed);
    assert_eq!(
        validated_storage_pair(&zero),
        [StorageError::ZeroValueSize; 2]
    );
    let outside = value_text(32, &reversed);
    let expected = StorageError::OutsideValue {
        offset: BitCount::new(64),
        size: BitCount::new(1),
        value_size: BitCount::new(32),
    };
    let replayed = domain_refusal::<ValueStorage>(&outside);
    assert!(
        matches!(replayed, StorageSourceError::ValidationStorage(source) if source == expected),
        "{replayed:?}"
    );
    let constructed = domain_refusal::<Storing>(&outside);
    assert!(
        matches!(constructed, StorageSourceError::ConstructedStorage(source) if source == expected),
        "{constructed:?}"
    );
}

#[test]
fn an_unproven_storage_replay_keeps_its_semantic_leaf_with_unknown_attribution() {
    use precision_wire_model::{
        ModelOperation, SourceObjectProvider, SourcePosition, SourceProvider, SourceSequence,
        SourceSequenceProvider, SourceValue, SourceVisitor, WireText, source_object_root,
        source_sequence_root,
    };

    #[derive(Debug)]
    struct Pieces<'source>(&'source SourceSequence<'source>);

    impl SourceProvider for Pieces<'_> {
        fn visit_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            let mut projected = ControlFlow::Break(());
            let _ = self.0.visit_element_occurrences(&mut |occurrence| {
                if occurrence.position() != position {
                    return ControlFlow::Continue(());
                }
                projected = occurrence.visit_source_root(visitor);
                ControlFlow::Break(())
            });
            projected
        }
    }

    impl SourceSequenceProvider for Pieces<'_> {
        fn visit_element_positions(
            &self,
            visitor: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            self.0
                .visit_element_occurrences(&mut |occurrence| visitor(occurrence.position()))
        }
    }

    #[derive(Debug)]
    struct Storage<'source>(Pieces<'source>);

    impl SourceProvider for Storage<'_> {
        fn visit_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            match position.value() {
                0 => visitor(SourceNode::Text(WireText::Utf8("32"))),
                1 => source_sequence_root(&self.0, visitor),
                _ => panic!("invalid storage position"),
            }
        }
    }

    impl SourceObjectProvider for Storage<'_> {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(WireText::Utf8("size"), SourcePosition::new(0))?;
            visitor(WireText::Utf8("pieces"), SourcePosition::new(1))
        }
    }

    let text = serde_json::to_vec(&[register_piece(64, 0, 1), register_piece(0, 2, 1)]).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(&text, &memory).unwrap();
    let mut outcome = None;
    let projected = document.project(&mut |context, node| {
        let SourceNode::Sequence(sequence) = node else {
            panic!("expected the fixture pieces")
        };
        let provider = Storage(Pieces(sequence));
        let operation = ModelOperation::raw(context);
        source_object_root(&provider, &mut |root| {
            outcome = Some(ValueStorage::with_source(&operation, root, &mut |_| {
                panic!("invalid storage reached the consumer")
            }));
            ControlFlow::Break(())
        })
    });
    assert!(
        matches!(projected, Ok(Projection::Stopped)),
        "{projected:?}"
    );
    let Some(Err(source)) = outcome else {
        panic!("the raw storage refusal must survive: {outcome:?}")
    };
    assert_eq!(
        ValueStorage::classify_source_failure(&source),
        precision_wire_model::SourceFailureClass::Unknown
    );
    assert!(
        matches!(
            source,
            StorageSourceError::Storage(StorageError::OutsideValue { offset, size, value_size })
                if (offset.get(), size.get(), value_size.get()) == (64, 1, 32)
        ),
        "{source:?}"
    );
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn borrowed_storage_keeps_coordinate_register_and_sorted_stack_failure_order() {
    let overlapping_value = value_text(32, &[register_piece(0, 0, 16), register_piece(8, 8, 16)]);
    for refusal in validated_storage_pair(&overlapping_value) {
        assert!(matches!(
            refusal,
            StorageError::OverlappingValuePieces { first, second }
                if first == BitCount::new(0) && second == BitCount::new(8)
        ));
    }
    let first = register_piece(64, 0, 8);
    let second = register_piece(72, 4, 8);
    let expected_first = serde_json::from_value::<StoragePiece>(first.clone())
        .unwrap()
        .location();
    let expected_second = serde_json::from_value::<StoragePiece>(second.clone())
        .unwrap()
        .location();
    let both = value_text(80, &[stack_piece(0, 0), stack_piece(32, 0), first, second]);
    for refusal in validated_storage_pair(&both) {
        assert!(matches!(
            refusal,
            StorageError::OverlappingLocations { first, second }
                if first == expected_first && second == expected_second
        ));
    }
    let first = stack_piece(0, 0);
    let second = stack_piece(64, 1);
    let expected_first = serde_json::from_value::<StoragePiece>(first.clone())
        .unwrap()
        .location();
    let expected_second = serde_json::from_value::<StoragePiece>(second.clone())
        .unwrap()
        .location();
    let sorted_overlap = value_text(96, &[first, stack_piece(32, 2), second]);
    for refusal in validated_storage_pair(&sorted_overlap) {
        assert!(matches!(
            refusal,
            StorageError::OverlappingLocations { first, second }
                if first == expected_first && second == expected_second
        ));
    }
}

#[test]
fn borrowed_storage_replays_both_modes_and_releases_workspace_on_stop_and_unwind() {
    let text = value_text(160, &five_stack_pieces());
    let owned = serde_json::from_slice::<ValueStorage>(&text).unwrap();
    let expected = [
        encode_record(&owned).unwrap(),
        encode_identity(&owned).unwrap(),
    ];
    let register_text = value_text(160, &five_register_pieces());
    let register_field_workspace = delivery_workspace::<StorageFields>(&register_text);
    let register_storage_workspace = delivery_workspace::<ValueStorage>(&register_text);
    let wrapper_workspace = register_storage_workspace - register_field_workspace;
    let stack_field_workspace = delivery_workspace::<StorageFields>(&text);
    assert!(wrapper_workspace > 0);
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(&text, &memory).unwrap();
    let mut calls = 0;
    assert_eq!(
        document
            .project(&mut |context, source| {
                <ValueStorage as SourceModel>::with_source(
                    &precision_wire_model::ModelOperation::raw(context),
                    source,
                    &mut |view| {
                        calls += 1;
                        assert_eq!(
                            memory.retained_bytes(),
                            stack_field_workspace + wrapper_workspace
                        );
                        for (mode, bytes) in [EmissionMode::Record, EmissionMode::Identity]
                            .into_iter()
                            .zip(&expected)
                        {
                            let mut output = ByteSink::default();
                            emit_scoped(view, mode, &mut output).unwrap();
                            assert_eq!(output.into_bytes(), *bytes);
                        }
                        ControlFlow::Break(())
                    },
                )
                .unwrap()
                .into()
            })
            .unwrap(),
        Projection::Stopped
    );
    assert_eq!(calls, 1);
    let unwind = catch_unwind(AssertUnwindSafe(|| {
        let _ = document.with_model::<ValueStorage, Infallible>(&mut |_| {
            panic!("storage source visitor unwind")
        });
    }));
    assert!(unwind.is_err());
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn borrowed_storage_keeps_the_original_small_workspace_refusal() {
    let text = value_text(160, &five_register_pieces());
    let bounds = bounds_with_pass_memory(511);
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(&text, &memory).unwrap();
    let outcome = document.project(&mut |context, source| {
        let ControlFlow::Continue(bytes) =
            precision_wire_model::model_source_factory_bytes::<ValueStorage>().unwrap()
        else {
            return ControlFlow::Break(());
        };
        let Ok(factory) = context.reserve(1, bytes) else {
            return ControlFlow::Break(());
        };
        let Ok(ControlFlow::Continue(bootstrap)) =
            precision_wire_model::prepare_model_source::<ValueStorage>(context)
        else {
            return ControlFlow::Break(());
        };
        drop(factory);
        let _ = precision_wire_model::project_model_source::<ValueStorage>(
            bootstrap,
            source,
            &mut |_| panic!("an unadmitted register map reached the visitor"),
        );
        ControlFlow::Continue(())
    });
    assert!(
        matches!(
            outcome,
            Err(SourceError::Admission {
                    source: ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit: 511,
                        attempted,
                    },
                    ..
            }) if attempted > 511
        ),
        "{outcome:?}"
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn borrowed_storage_accepts_the_same_positional_fields_as_owned_construction() {
    let positional = serde_json::to_vec(&(BitCount::new(160), five_stack_pieces())).unwrap();
    let owned = serde_json::from_slice::<ValueStorage>(&positional).unwrap();
    let expected = encode_record(&owned).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let document = SourceDocument::parse(&positional, &memory).unwrap();
    assert_eq!(
        document
            .with_model::<ValueStorage, Infallible>(&mut |view| {
                let mut output = ByteSink::default();
                emit_scoped(view, EmissionMode::Record, &mut output).unwrap();
                assert_eq!(output.into_bytes(), expected);
                Ok(ControlFlow::Continue(()))
            })
            .unwrap(),
        Projection::Completed
    );
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}
