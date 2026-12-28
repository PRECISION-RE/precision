use crate::codec::stored_root::StoredMemberContext;

use std::cell::Cell;

use precision_resource_bounds::{
    DiagnosticContinuation, DiagnosticReservations, ResourceBound, ResourceBoundError,
    ResourceBounds, ScopedMemory,
};

use super::*;

#[test]
fn checked_element_span_uses_the_direct_member_and_requires_complete_source() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let sibling = memory.reserve(32).unwrap();
    let checkpoint = || Ok::<_, Infallible>(());
    let bytes = br#"{"decoy":{"element":{}},"content":{"element":{"address":{"address":"7"}},"value":{"element":{}}}}"#;
    let ControlFlow::Continue(Some(span)) =
        read_stored_claim_element_span_checked(bytes, &memory, &checkpoint).unwrap()
    else {
        panic!("the exact content element must be observed")
    };
    assert_eq!(&bytes[span], br#"{"address":{"address":"7"}}"#);
    let escaped = br#"{"content":{"\u0065lement":{}}}"#;
    assert_eq!(
        read_stored_claim_element_span_checked(escaped, &memory, &checkpoint).unwrap(),
        ControlFlow::Continue(None)
    );
    let damaged = br#"{"content":{"element":{}},"status":}"#;
    assert!(read_stored_claim_element_span_checked(damaged, &memory, &checkpoint).is_err());
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn checked_element_span_keeps_the_source_account_refusal_at_the_original_event() {
    #[derive(Default)]
    struct Admission {
        bounds: ResourceBounds,
        delivered: Cell<usize>,
    }

    impl ResourceAdmission for Admission {
        type Error = ResourceBoundError;
        type Registration = ();

        fn resource_refusal(&self, source: Self::Error) -> Self::Error {
            source
        }

        fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
            self.bounds.check(bound, attempted)
        }

        fn checked_total(
            &self,
            bound: ResourceBound,
            current: u64,
            added: u64,
        ) -> Result<u64, Self::Error> {
            self.bounds.checked_total(bound, current, added)
        }

        fn admit_source_scratch(
            &self,
            current: u64,
            added: u64,
            registration: &mut (),
        ) -> Result<(), Self::Error> {
            self.bounds
                .admit_source_scratch(current, added, registration)
        }

        fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
            let seen = self.delivered.get() + 1;
            self.delivered.set(seen);
            Some(if seen == 2 {
                Err(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 17,
                    attempted: 18,
                })
            } else {
                Ok(())
            })
        }

        fn prepare_diagnostic_retention(
            &self,
            reservations: DiagnosticReservations<'_, '_>,
            resume: &mut DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            self.bounds
                .prepare_diagnostic_retention(reservations, resume)
        }
    }

    let admission = Admission::default();
    let memory = ScopedMemory::new(&admission);
    let sibling = memory.reserve(32).unwrap();
    let checkpoint = || Ok::<_, Infallible>(());
    let outcome = read_stored_claim_element_span_checked(
        br#"{"content":{"element":{}}}"#,
        &memory,
        &checkpoint,
    );
    assert!(
        matches!(
            outcome,
            Err(SourceError::Admission {
                offset: 1,
                source: ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 17,
                    attempted: 18
                },
            })
        ),
        "{outcome:?}"
    );
    assert_eq!(admission.delivered.get(), 2);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn claim_scalar_proof_uses_original_checkpoint_and_typed_fallback() {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let fail = Cell::new(false);
    let checkpoint = || {
        if fail.replace(false) {
            Err(std::io::Error::from(std::io::ErrorKind::Interrupted))
        } else {
            Ok(())
        }
    };
    let offset = b"{\"status\":".len();
    for bytes in [
        br#"{"status":"active"}"#.as_slice(),
        br#"{"status":"act\u0069ve"}"#,
    ] {
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(bytes, &memory, &checkpoint).unwrap()
        else {
            panic!("the original declaration must parse")
        };
        let members = CanonicalStoredMembers {
            document: &document,
            positions: &super::super::StoredPositions::<1>::from_slots(|_| {
                Some(SourcePosition::new(offset))
            }),
            context: StoredMemberContext::new(1, false),
        };
        let mut frame = memory
            .reserve(size_of::<
                CheckedValue<
                    precision_resource_bounds::ResourceBoundError,
                    std::io::Error,
                    Option<ClaimStatus>,
                >,
            >() as u64)
            .unwrap();
        let retained = memory.retained_bytes();
        let mut read = || {
            members.read_literal_field::<ClaimStatus, _>(
                0,
                offset,
                &mut frame,
                ClaimSourceError::stored_status,
                enum_text_workspace::<ClaimStatus>(),
                read_status_literal,
            )
        };
        assert_eq!(read().unwrap(), ControlFlow::Continue(ClaimStatus::Active));
        fail.set(true);
        assert!(matches!(read(), Err(ModelSourceError::Source {
            source: SourceError::Checkpoint { offset: actual, source },
        }) if actual == offset && source.kind() == std::io::ErrorKind::Interrupted));
        assert_eq!(memory.retained_bytes(), retained);
    }
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn validated_claim_id_keeps_the_original_lexer_refusal() {
    use crate::codec::CompareSink;
    use std::io;

    let memory_bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&memory_bounds);
    let bytes = format!(r#"{{"id":"{}"}}"#, "0".repeat(64));
    let offset = br#"{"id":"#.len();
    let stop = Cell::new(false);
    let calls = Cell::new(0);
    let checkpoint = || {
        calls.set(calls.get() + 1);
        if stop.get() && calls.get() == 2 {
            Err(io::Error::from(io::ErrorKind::Interrupted))
        } else {
            Ok(())
        }
    };
    let ControlFlow::Continue(document) =
        SourceDocument::parse_checked(bytes.as_bytes(), &memory, &checkpoint).unwrap()
    else {
        panic!("stopped parsing the checked identifier")
    };
    let positions = super::super::StoredPositions::<3>::from_slots(|index| {
        (index == 1).then(|| SourcePosition::new(offset))
    });
    let members = CanonicalStoredMembers {
        document: &document,
        positions: &positions,
        context: StoredMemberContext::new(1, false),
    };
    let spelling = &bytes.as_bytes()[offset..bytes.len() - 1];
    let mut sink = CompareSink::new(spelling);
    assert_eq!(
        emit_validated_claim_id(&members, EmissionMode::Record, &mut sink, 0).unwrap(),
        Some(Projection::Completed)
    );
    sink.finish().unwrap();

    let retained = memory.retained_bytes();
    stop.set(true);
    calls.set(0);
    let mut sink = CompareSink::new(spelling);
    assert!(matches!(
        emit_validated_claim_id(&members, EmissionMode::Record, &mut sink, 0),
        Err(StoredRootError::ReplaySource { source: SourceError::Checkpoint { offset: actual, source } })
            if actual == offset && source.kind() == io::ErrorKind::Interrupted
    ));
    assert_eq!(calls.get(), 2);
    assert_eq!(memory.retained_bytes(), retained);
}

#[test]
fn checked_claim_status_keeps_the_source_refusal_before_emission() {
    use std::io;

    struct Sink<'a> {
        checkpoints: &'a Cell<usize>,
        first_write: Option<usize>,
        bytes: Vec<u8>,
    }

    impl EmissionSink for Sink<'_> {
        fn accept(&mut self, bytes: &[u8]) -> Result<(), crate::codec::EmissionError> {
            self.first_write
                .get_or_insert_with(|| self.checkpoints.get());
            self.bytes.extend_from_slice(bytes);
            Ok(())
        }
    }

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let calls = Cell::new(0);
    let refuse_at = Cell::new(None);
    let checkpoint = || {
        let next = calls.get() + 1;
        calls.set(next);
        if refuse_at.get() == Some(next) {
            return Err(io::Error::from(io::ErrorKind::Interrupted));
        }
        Ok(())
    };
    for (bytes, spelling) in [
        (
            br#"{"status":"active"}"#.as_slice(),
            br#""active""#.as_slice(),
        ),
        (
            br#"{"status":"retracted"}"#.as_slice(),
            br#""retracted""#.as_slice(),
        ),
    ] {
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(bytes, &memory, &checkpoint).unwrap()
        else {
            panic!("expected the checked status member")
        };
        let positions = super::super::StoredPositions::<3>::from_slots(|index| {
            (index == 2).then(|| SourcePosition::new(br#"{"status":"#.len()))
        });
        let members = CanonicalStoredMembers {
            document: &document,
            positions: &positions,
            context: StoredMemberContext::new(1, false),
        };
        let retained = memory.retained_bytes();
        let mut sink = Sink {
            checkpoints: &calls,
            first_write: None,
            bytes: Vec::new(),
        };
        calls.set(0);
        assert_eq!(
            emit_validated_claim_status(&members, EmissionMode::Record, &mut sink).unwrap(),
            Some(Projection::Completed),
        );
        assert_eq!(sink.bytes, spelling);
        let first = sink.first_write.unwrap();
        assert!(first > spelling.len());

        calls.set(0);
        refuse_at.set(Some(first - 2));
        let mut sink = Sink {
            checkpoints: &calls,
            first_write: None,
            bytes: Vec::new(),
        };
        let error =
            emit_validated_claim_status(&members, EmissionMode::Record, &mut sink).unwrap_err();
        assert!(matches!(error,
            StoredRootError::ReplaySource { source: SourceError::Checkpoint { source, .. } }
                if source.kind() == io::ErrorKind::Interrupted
        ));
        assert_eq!(sink.bytes, [] as [u8; 0]);
        assert_eq!(memory.retained_bytes(), retained);
        refuse_at.set(None);
    }
}

#[test]
fn borrowed_claim_id_keeps_character_checkpoints_and_the_sink_refusal() {
    struct Sink {
        accepted: usize,
        refuse_at: usize,
    }

    impl EmissionSink for Sink {
        fn accept(&mut self, _: &[u8]) -> Result<(), crate::codec::EmissionError> {
            if self.accepted == self.refuse_at {
                return Err(crate::codec::EmissionError::Sink);
            }
            self.accepted += 1;
            Ok(())
        }
    }

    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let id = ClaimId::from_digest([0xab; 32]);
    let bytes = format!(r#"{{"id":"{id}"}}"#);
    let offset = br#"{"id":"#.len();
    let checkpoints = Cell::new(0);
    let checkpoint = || {
        checkpoints.set(checkpoints.get() + 1);
        Ok::<(), Infallible>(())
    };
    let ControlFlow::Continue(document) =
        SourceDocument::parse_checked(bytes.as_bytes(), &memory, &checkpoint).unwrap()
    else {
        panic!("expected the checked digest member");
    };
    let positions = super::super::StoredPositions::<3>::from_slots(|index| {
        (index == 1).then(|| SourcePosition::new(offset))
    });
    let members = CanonicalStoredMembers {
        document: &document,
        positions: &positions,
        context: StoredMemberContext::new(1, false),
    };
    let retained = memory.retained_bytes();
    for mode in [EmissionMode::Record, EmissionMode::Identity] {
        for refuse_at in [0, 1, 21, 65] {
            let mut original = Sink {
                accepted: 0,
                refuse_at,
            };
            checkpoints.set(0);
            let owned = members.emit_validated_field(
                1,
                &id,
                mode,
                &mut original,
                ClaimSourceError::stored_id,
            );
            let count = checkpoints.get();
            let mut actual = Sink {
                accepted: 0,
                refuse_at,
            };
            checkpoints.set(0);
            let borrowed = emit_validated_claim_id(&members, mode, &mut actual, 0);
            for result in [owned, borrowed] {
                assert!(
                    matches!(
                        result,
                        Err(StoredRootError::CheckedEmission {
                            source: crate::codec::CheckedEmissionError::Emission(
                                crate::codec::EmissionError::Sink
                            ),
                        })
                    ),
                    "{result:?}"
                );
            }
            assert_eq!(actual.accepted, original.accepted);
            assert_eq!(checkpoints.get(), count);
            assert_eq!(memory.retained_bytes(), retained);
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step under one account"
)]
#[test]
fn borrowed_claim_id_stops_at_the_same_character_on_both_source_accounts() {
    struct Admission {
        bounds: ResourceBounds,
        local_checkpoints: bool,
        refused: Cell<bool>,
    }

    fn refusal() -> ResourceBoundError {
        ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory,
            limit: 17,
            attempted: 18,
        }
    }

    impl ResourceAdmission for Admission {
        type Error = ResourceBoundError;
        type Registration = ();

        fn resource_refusal(&self, source: Self::Error) -> Self::Error {
            source
        }

        fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
            self.bounds.check(bound, attempted)
        }

        fn checked_total(
            &self,
            bound: ResourceBound,
            current: u64,
            added: u64,
        ) -> Result<u64, Self::Error> {
            self.bounds.checked_total(bound, current, added)
        }

        fn admit_source_scratch(
            &self,
            current: u64,
            added: u64,
            registration: &mut (),
        ) -> Result<(), Self::Error> {
            if !self.local_checkpoints && self.refused.get() {
                return Err(refusal());
            }
            self.bounds
                .admit_source_scratch(current, added, registration)
        }

        fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
            self.local_checkpoints.then(|| {
                if self.refused.get() {
                    Err(refusal())
                } else {
                    Ok(())
                }
            })
        }

        fn prepare_diagnostic_retention(
            &self,
            reservations: DiagnosticReservations<'_, '_>,
            resume: &mut DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            self.bounds
                .prepare_diagnostic_retention(reservations, resume)
        }
    }

    struct Sink<'source> {
        refused: &'source Cell<bool>,
        bytes: Vec<u8>,
    }

    impl EmissionSink for Sink<'_> {
        fn accept(&mut self, bytes: &[u8]) -> Result<(), crate::codec::EmissionError> {
            assert!(
                !self.refused.get(),
                "the original account stopped before this character"
            );
            self.bytes.extend_from_slice(bytes);
            if self.bytes.len() == 2 {
                self.refused.set(true);
            }
            Ok(())
        }
    }

    let id = ClaimId::from_digest([0xab; 32]);
    let bytes = format!(r#"{{"id":"{id}"}}"#);
    let offset = br#"{"id":"#.len();
    for local_checkpoints in [false, true] {
        let admission = Admission {
            bounds: ResourceBounds::default(),
            local_checkpoints,
            refused: Cell::new(false),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let checkpoint = || Ok::<_, Infallible>(());
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(bytes.as_bytes(), &memory, &checkpoint).unwrap()
        else {
            panic!("expected the checked digest member");
        };
        let positions = super::super::StoredPositions::<3>::from_slots(|index| {
            (index == 1).then(|| SourcePosition::new(offset))
        });
        let members = CanonicalStoredMembers {
            document: &document,
            positions: &positions,
            context: StoredMemberContext::new(1, false),
        };
        let retained = memory.retained_bytes();
        for borrowed in [false, true] {
            admission.refused.set(false);
            let mut sink = Sink {
                refused: &admission.refused,
                bytes: Vec::new(),
            };
            let result = if borrowed {
                emit_validated_claim_id(&members, EmissionMode::Record, &mut sink, 0)
            } else {
                members.emit_validated_field(
                    1,
                    &id,
                    EmissionMode::Record,
                    &mut sink,
                    ClaimSourceError::stored_id,
                )
            };
            let source =
                result.expect_err("the original source account refuses the next character");
            let mut causes: Option<&(dyn std::error::Error + 'static)> = Some(&source);
            let mut preserved = false;
            while let Some(cause) = causes {
                if cause
                    .downcast_ref::<ResourceBoundError>()
                    .is_some_and(|error| {
                        matches!(
                            error,
                            ResourceBoundError::LimitReached {
                                bound: ResourceBound::PassMemory,
                                limit: 17,
                                attempted: 18,
                            }
                        )
                    })
                {
                    preserved = true;
                    break;
                }
                causes = cause.source();
            }
            assert!(preserved, "{source:?}");
            assert_eq!(sink.bytes, b"\"a");
            assert_eq!(memory.retained_bytes(), retained);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

#[test]
fn proved_name_keeps_the_original_terminal_checkpoint_after_entry_admission() {
    let declaration = StoredClaimDeclaration {
        element: Element::Type {
            type_id: precision_types::TypeId::from_digest([7; 32]),
        },
        anchor: None,
        class: precision_claims::SourceClass::DebugInformation,
        evidence: precision_claims::EvidenceClass::Exact,
        attribution: None,
        detail_present: false,
        dependencies_empty: true,
        decision_present: false,
        name_role: Some(NameRole::Primary),
    };
    let bytes = br#"{"content":{"value":{"kind":"name","name":"symbol","role":"primary"}}}"#;
    let position = SourcePosition::new(b"{\"content\":".len());
    for shared in [false, true] {
        let admission = NameAdmission {
            bounds: ResourceBounds::default(),
            shared,
            entries: Cell::new(0),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let armed = Cell::new(false);
        let checkpoint = || {
            if armed.get() && admission.entries.get() != 0 {
                Err(std::io::Error::from(std::io::ErrorKind::TimedOut))
            } else {
                Ok(())
            }
        };
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(bytes, &memory, &checkpoint).unwrap()
        else {
            panic!("the source grammar must be checked before reading the Name");
        };
        let mut frame = memory
            .reserve(size_of::<
                CheckedValue<ResourceBoundError, std::io::Error, StoredClaimIdentityInputs>,
            >() as u64)
            .unwrap();
        let retained = memory.retained_bytes();
        let ready =
            read_proved_name_identity(&document, position, &mut frame, &declaration).unwrap();
        assert!(ready.is_continue());
        assert_eq!(admission.entries.replace(0), 1);
        armed.set(true);
        let refused = read_proved_name_identity(&document, position, &mut frame, &declaration);
        assert!(matches!(refused, Err(ModelSourceError::Source {
            source: SourceError::Checkpoint { offset, source },
        }) if offset == position.value() && source.kind() == std::io::ErrorKind::TimedOut));
        assert_eq!(admission.entries.get(), 1);
        assert_eq!(memory.retained_bytes(), retained);
        drop(frame);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

struct NameAdmission {
    bounds: ResourceBounds,
    shared: bool,
    entries: Cell<usize>,
}

impl ResourceAdmission for NameAdmission {
    type Error = ResourceBoundError;
    type Registration = ();

    fn resource_refusal(&self, source: Self::Error) -> Self::Error {
        source
    }

    fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
        self.bounds.check(bound, attempted)?;
        if matches!(bound, ResourceBound::EntryCount) {
            assert_eq!(attempted, 0);
            self.entries.set(self.entries.get() + 1);
        }
        Ok(())
    }

    fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        added: u64,
    ) -> Result<u64, Self::Error> {
        self.bounds.checked_total(bound, current, added)
    }

    fn admit_source_scratch(
        &self,
        current: u64,
        added: u64,
        registration: &mut (),
    ) -> Result<(), Self::Error> {
        self.bounds
            .admit_source_scratch(current, added, registration)
    }

    fn shares_live_and_source_admission(&self) -> bool {
        self.shared
    }

    fn prepare_diagnostic_retention(
        &self,
        reservations: DiagnosticReservations<'_, '_>,
        resume: &mut DiagnosticContinuation<'_>,
    ) -> Result<(), Self::Error> {
        self.bounds
            .prepare_diagnostic_retention(reservations, resume)
    }
}

#[test]
fn proved_text_replay_admits_the_character_consumer_before_delivery() {
    use precision_claims::ContentProjectionError;
    use precision_wire_model::WireText;

    const CONSUMER_BYTES: u64 = 192;
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let bytes = br#"{"content":{"name":"a\u0062c"}}"#;
    let state = TextReplayCheckpoint::default();
    let checkpoint = || state.check(&memory);
    let ControlFlow::Continue(document) =
        SourceDocument::parse_checked(bytes, &memory, &checkpoint).unwrap()
    else {
        panic!("the source grammar must be checked first");
    };
    let content = SourcePosition::new(br#"{"content":"#.len());
    let name = SourcePosition::new(br#"{"content":{"name":"#.len());
    let caller_bytes = size_of::<TextReplayReply>() as u64;
    let mut frame = memory.reserve(caller_bytes).unwrap();
    let workspaces = [0, CONSUMER_BYTES, 2 * CONSUMER_BYTES];
    let mut at_delivery = [0; 3];
    let mut at_terminal = [0; 3];
    for ((work, retained), terminal) in workspaces
        .into_iter()
        .zip(&mut at_delivery)
        .zip(&mut at_terminal)
    {
        let mut decoded = ['\0'; 3];
        let mut length = 0;
        let outcome = document
            .with_proved_member_text::<Claim, (), ContentProjectionError>(
                content,
                &mut frame,
                size_of::<([char; 3], usize)>(),
                |_, replay| {
                    Ok(replay(name, None, work, &mut |text| {
                        *retained = memory.retained_bytes();
                        let WireText::Characters(characters) = text else {
                            panic!("the original escaped string must deliver Unicode scalars");
                        };
                        let delivered = characters.visit_characters(&mut |character| {
                            decoded[length] = character;
                            length += 1;
                            ControlFlow::Continue(())
                        });
                        state.observe_terminal.set(delivered.is_continue());
                        Ok(delivered)
                    })?)
                },
            )
            .unwrap();
        assert_eq!(outcome, ControlFlow::Continue(()));
        assert_eq!(decoded, ['a', 'b', 'c']);
        *terminal = state.terminal_bytes.replace(0);
        assert!(*terminal > caller_bytes);
        assert!(!state.observe_terminal.get());
        assert_eq!(memory.retained_bytes(), caller_bytes);
    }
    // The decoder can reuse the pending failure reply. Once the decoder is
    // the largest phase, every extra consumer byte must be admitted.
    assert!(at_delivery[1] > at_delivery[0]);
    assert_eq!(at_delivery[2] - at_delivery[1], CONSUMER_BYTES);
    assert_eq!(at_terminal, [at_terminal[0]; 3]);
    for ((work, delivered), terminal) in workspaces.into_iter().zip(at_delivery).zip(at_terminal) {
        assert!(delivered >= terminal + work);
    }

    // Allow model entry and refuse the following original token check.
    state.stop_preflight_after.set(2);
    let refused = document.with_proved_member_text::<Claim, (), ContentProjectionError>(
        content,
        &mut frame,
        0,
        |_, _| panic!("refused token preflight reached the action"),
    );
    assert!(
        matches!(&refused, Err(ModelSourceError::Source {
        source: SourceError::Checkpoint { offset, source },
    }) if *offset == content.value() && source.kind() == std::io::ErrorKind::TimedOut),
        "{refused:?}"
    );
    assert_eq!(memory.retained_bytes(), caller_bytes);

    let refused = document.with_proved_member_text::<Claim, (), ContentProjectionError>(
        content,
        &mut frame,
        0,
        |_, replay| {
            state.interrupted.set(true);
            Ok(replay(name, None, u64::MAX, &mut |_| {
                panic!("interrupted replay reached its consumer")
            })?)
        },
    );
    assert!(
        matches!(&refused, Err(ModelSourceError::Source {
        source: SourceError::Checkpoint { offset, source },
    }) if (name.value()..bytes.len()).contains(offset) && source.kind() == std::io::ErrorKind::Interrupted),
        "{refused:?}"
    );
    assert_eq!(memory.retained_bytes(), caller_bytes);
    drop(frame);
    assert_eq!(memory.retained_bytes(), 0);
}

type TextReplayReply = Result<
    ControlFlow<()>,
    ModelSourceError<
        ResourceBoundError,
        <Claim as precision_wire_model::SourceModel>::Error,
        Infallible,
        std::io::Error,
    >,
>;

#[derive(Default)]
struct TextReplayCheckpoint {
    interrupted: Cell<bool>,
    stop_preflight_after: Cell<u8>,
    observe_terminal: Cell<bool>,
    terminal_bytes: Cell<u64>,
}

impl TextReplayCheckpoint {
    fn check(&self, memory: &ScopedMemory<'_, ResourceBounds>) -> std::io::Result<()> {
        let polls = self.stop_preflight_after.get();
        if polls != 0 {
            self.stop_preflight_after.set(polls - 1);
            if polls == 1 {
                return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
            }
        }
        if self.observe_terminal.replace(false) {
            self.terminal_bytes.set(memory.retained_bytes());
        }
        if self.interrupted.get() {
            Err(std::io::Error::from(std::io::ErrorKind::Interrupted))
        } else {
            Ok(())
        }
    }
}
