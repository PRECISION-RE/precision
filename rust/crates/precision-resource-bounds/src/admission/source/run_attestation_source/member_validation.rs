use std::ops::ControlFlow;

use super::AttestationMembers;
use precision_wire_model::{
    CollectionSourceError, ObjectModelError, Projection, ProjectionError, ScratchGrant,
    ScratchRefusal, SourceContext, SourceNode, SourceObject, SourceOccurrence,
    TypedFailureBoundaryError, TypedFailureCapture, WireText,
    visit_source_member_occurrences_in_with_capture,
};
use strum::IntoEnumIterator;

use crate::{ResourceBound, RunAttestationMemberError};

type MemberValidationError = ObjectModelError<RunAttestationMemberError>;
type State<'call, 'account, 'source> = (
    &'call SourceContext<'account>,
    &'source SourceObject<'source>,
    &'call mut AttestationMembers<'source>,
    &'call ScratchGrant<'account>,
    ScratchGrant<'account>,
);

pub(super) fn visit<'source>(
    context: &SourceContext<'_>,
    object: &'source SourceObject<'source>,
    occurrences: &mut AttestationMembers<'source>,
    enclosing_capture: &TypedFailureCapture,
) -> Result<Projection, MemberValidationError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    // TODO: Admit the caller's first attempt and returned result through their actual handoff.
    let attempt_bytes = match const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<State<'_, '_, '_>>(),
                size_of::<State<'_, '_, '_>>(),
                size_of::<
                    fn(
                        &TypedFailureCapture,
                        State<'_, '_, '_>,
                    ) -> Result<Projection, MemberValidationError>,
                >(),
                size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
                size_of::<Result<Projection, MemberValidationError>>(),
                size_of::<Result<u64, ProjectionError>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of::<u64>(),
            ],
        )
    } {
        Ok(bytes) => bytes,
        Err(source) => return select(enclosing_capture, source.into()),
    };
    let attempt = context.reserve(1, attempt_bytes);
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let attempt = match attempt {
        Ok(attempt) => attempt,
        Err(source) => return select(enclosing_capture, source.into()),
    };
    let bytes = match const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<TypedFailureCapture>(),
                size_of::<Result<Projection, MemberValidationError>>(),
                size_of::<Result<Projection, TypedFailureBoundaryError<MemberValidationError>>>(),
                size_of::<ScratchGrant<'_>>(),
            ],
        )
    } {
        Ok(bytes) => bytes,
        Err(source) => return select(enclosing_capture, source.into()),
    };
    let capture_owner = context.reserve(1, bytes);
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let capture_owner = match capture_owner {
        Ok(capture_owner) => capture_owner,
        Err(source) => return select(enclosing_capture, source.into()),
    };
    let outcome = precision_wire_model::with_typed_failure_state(
        (context, object, occurrences, &capture_owner, attempt),
        visit_scoped,
    )
    .map_err(|source| match source {
        TypedFailureBoundaryError::Operation(source) => source,
        TypedFailureBoundaryError::Unreported => MemberValidationError::UnreportedTypedFailure,
    });
    let outcome = match outcome {
        Ok(projection) => Ok(projection),
        Err(source) => select(enclosing_capture, source),
    };
    drop(capture_owner);
    if outcome.is_ok() && precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    outcome
}

fn visit_scoped(
    capture: &TypedFailureCapture,
    (context, object, occurrences, _capture_owner, attempt): State<'_, '_, '_>,
) -> Result<Projection, MemberValidationError> {
    let bytes = match const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<&SourceContext<'_>>(),
                size_of::<&SourceObject<'_>>(),
                size_of::<&mut AttestationMembers<'_>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of::<Result<Projection, MemberValidationError>>(),
            ],
        )
    } {
        Ok(bytes) => bytes,
        Err(source) => return select(capture, source.into()),
    };
    let frame = match context.reserve(1, bytes) {
        Ok(frame) => frame,
        Err(source) => return select(capture, source.into()),
    };
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let outcome = visit_prepared(capture, context, object, occurrences, attempt);
    drop(frame);
    if outcome.is_ok() && precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    outcome
}

fn visit_prepared<'source>(
    capture: &TypedFailureCapture,
    context: &SourceContext<'_>,
    object: &'source SourceObject<'source>,
    occurrences: &mut AttestationMembers<'source>,
    attempt: ScratchGrant<'_>,
) -> Result<Projection, MemberValidationError> {
    let support_bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Result<(u64, u64), ProjectionError>>(),
                size_of::<(u64, u64)>(),
                size_of::<u64>(),
                size_of::<u64>(),
                size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
                size_of::<ScratchGrant<'_>>(),
            ],
        )
    };
    let support_bytes = match support_bytes {
        Ok(bytes) => bytes,
        Err(source) => return select(capture, source.into()),
    };
    let support = match context.reserve(1, support_bytes) {
        Ok(grant) => grant,
        Err(source) => return select(capture, source.into()),
    };
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    drop(attempt);
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let (resident_bytes, setup_bytes) = match callback_bytes(member_callback) {
        Ok(bytes) => bytes,
        Err(source) => return select(capture, source.into()),
    };
    let resident = match context.reserve(1, resident_bytes) {
        Ok(grant) => grant,
        Err(source) => return select(capture, source.into()),
    };
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let setup = match context.reserve(1, setup_bytes) {
        Ok(grant) => grant,
        Err(source) => return select(capture, source.into()),
    };
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let outcome = {
        let constructor: fn(_) -> _ = member_callback;
        let mut callback = constructor((context, occurrences));
        drop(setup);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        drop(support);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(Projection::Stopped);
        }
        match visit_source_member_occurrences_in_with_capture(
            context,
            object,
            &mut callback,
            capture,
        ) {
            Ok(projection) => Ok(projection),
            Err(source) => select(capture, MemberValidationError::Members(source)),
        }
    };
    drop(resident);
    if outcome.is_ok() && precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    outcome
}

fn select(
    capture: &TypedFailureCapture,
    source: MemberValidationError,
) -> Result<Projection, MemberValidationError> {
    if capture.owns_stop() {
        return Err(source);
    }
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(Projection::Stopped);
    }
    if capture.capture()? {
        Err(source)
    } else {
        Ok(Projection::Stopped)
    }
}

fn callback_bytes<'call, 'account: 'call, 'source: 'call, Callback, Constructor>(
    _: Constructor,
) -> Result<(u64, u64), ProjectionError>
where
    Constructor: FnOnce(
        (
            &'call SourceContext<'account>,
            &'call mut AttestationMembers<'source>,
        ),
    ) -> Callback,
{
    let resident = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Callback>(),
                size_of::<Result<Projection, CollectionSourceError<RunAttestationMemberError>>>(),
                size_of::<ScratchGrant<'_>>(),
            ],
        )
    }?;
    let setup = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Constructor>(),
                size_of::<(&SourceContext<'_>, &mut AttestationMembers<'_>)>(),
                size_of::<(&SourceContext<'_>, &mut AttestationMembers<'_>)>(),
                size_of::<fn((&SourceContext<'_>, &mut AttestationMembers<'_>)) -> Callback>(),
                size_of::<Callback>(),
            ],
        )
    }?;
    Ok((resident, setup))
}

fn member_callback<'call, 'account: 'call, 'source: 'call>(
    (context, occurrences): (
        &'call SourceContext<'account>,
        &'call mut AttestationMembers<'source>,
    ),
) -> impl FnMut(
    WireText<'_>,
    SourceOccurrence<'source>,
    SourceNode<'_>,
) -> Result<ControlFlow<()>, RunAttestationMemberError>
+ 'call {
    move |name, occurrence, node| {
        let mut selected = None;
        for (bound, slot) in ResourceBound::iter().zip(occurrences.writers()) {
            match bound
                .matches_wire_name(name)
                .map_err(RunAttestationMemberError::Projection)?
            {
                ControlFlow::Continue(true) => {
                    selected = Some((bound, slot));
                    break;
                }
                ControlFlow::Continue(false) => {}
                ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
            }
        }
        let (bound, slot) = selected.ok_or_else(|| RunAttestationMemberError::UnknownName {
            decoded_bytes: name.utf8_len(),
        })?;
        if super::limit_validation::validate(context, bound, node)? == Projection::Stopped {
            return Ok(ControlFlow::Break(()));
        }
        slot(occurrence).map_err(|source| RunAttestationMemberError::Projection(source.into()))?;
        Ok(ControlFlow::Continue(()))
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, ops::ControlFlow};

    use super::AttestationMembers;
    use precision_wire_model::{
        CharacterVisitor, CollectionSourceError, ModelProjectionError, ObjectModelError,
        ReleaseToken, ScratchAccount, ScratchRefusal, SourceContext, SourceNode,
        SourceObjectProvider, SourcePosition, SourceProvider, SourceScratchReceipt, SourceVisitor,
        TypedFailureCapture, WireCharacters, WireText, source_object_root,
    };

    use crate::{ResourceBound, RunAttestationMemberError};

    #[derive(Debug, bon::Builder)]
    struct Account<'a> {
        capture: &'a TypedFailureCapture,
        armed: &'a Cell<bool>,
        attempted: &'a Cell<bool>,
        member_returned: &'a Cell<bool>,
        frame_attempted: &'a Cell<bool>,
        outer_attempted: &'a Cell<bool>,
        #[builder(default)]
        retained: Cell<u64>,
        #[builder(default)]
        attempts: Cell<usize>,
        #[builder(default)]
        live_grants: Cell<usize>,
    }

    impl ScratchAccount for Account<'_> {
        fn reserve(&self, count: u64, size: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
            self.attempts.set(self.attempts.get() + 1);
            let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
            self.retained.set(
                self.retained
                    .get()
                    .checked_add(bytes)
                    .ok_or(ScratchRefusal)?,
            );
            self.live_grants.set(self.live_grants.get() + 1);
            Ok(SourceScratchReceipt::raw())
        }

        fn release(&self, _: ReleaseToken, count: u64, size: u64) {
            // The live grants are the sibling, capture owner and member frame at this handoff.
            if self.member_returned.get() && self.live_grants.get() == 3 {
                self.frame_attempted.set(true);
                assert!(!self.capture.owns_stop());
                assert_eq!(self.capture.capture(), Ok(false));
            }
            if self.member_returned.get() && self.live_grants.get() == 2 {
                self.outer_attempted.set(true);
                assert!(self.capture.owns_stop());
                assert_eq!(self.capture.capture(), Ok(false));
            }
            self.live_grants.set(self.live_grants.get() - 1);
            self.retained.set(
                self.retained
                    .get()
                    .checked_sub(count.checked_mul(size).unwrap())
                    .unwrap(),
            );
            if self.armed.replace(false) {
                self.attempted.set(true);
                assert_eq!(self.capture.capture(), Ok(false));
            }
        }

        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }

    #[derive(Debug)]
    struct InvalidCharacters<'a>(&'a Cell<bool>);

    impl WireCharacters for InvalidCharacters<'_> {
        fn utf8_len(&self) -> usize {
            1
        }

        fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
            let outcome = visitor('x');
            self.0.set(true);
            outcome
        }
    }

    #[derive(Debug, bon::Builder)]
    struct InvalidMember<'a> {
        characters: InvalidCharacters<'a>,
        member_entries: &'a Cell<usize>,
        position_entries: &'a Cell<usize>,
        returned: &'a Cell<bool>,
    }

    impl SourceProvider for InvalidMember<'_> {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            self.position_entries.set(self.position_entries.get() + 1);
            visitor(SourceNode::Text(WireText::Characters(&self.characters)))
        }
    }

    impl SourceObjectProvider for InvalidMember<'_> {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            self.member_entries.set(self.member_entries.get() + 1);
            let outcome = visitor(WireText::Utf8("pass-memory"), SourcePosition::new(0));
            self.returned.set(true);
            if outcome.is_break() {
                return ControlFlow::Break(());
            }
            panic!("member traversal continued after the invalid limit")
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step, its order being what it checks"
    )]
    fn actual_attestation_failure_precedes_its_outer_raw_release() {
        #[derive(Debug)]
        struct EmptyObject;
        impl SourceProvider for EmptyObject {
            fn visit_source_position(
                &self,
                _: SourcePosition,
                _: &mut SourceVisitor<'_>,
            ) -> ControlFlow<()> {
                panic!("an empty object has no positions")
            }
        }
        impl SourceObjectProvider for EmptyObject {
            fn visit_member_positions(
                &self,
                _: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
            ) -> ControlFlow<()> {
                ControlFlow::Continue(())
            }
        }
        use precision_decimal_integer::DecimalSourceError;
        use precision_wire_model::{
            SourceValue, model_source_factory_bytes, prepare_model_source, project_model_source,
            visit_source_child,
        };
        use std::cell::RefCell;

        #[derive(Debug)]
        struct ZeroRoot<'a>(&'a Cell<usize>);
        impl SourceValue for ZeroRoot<'_> {
            fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
                self.0.set(self.0.get() + 1);
                ControlFlow::Continue(())
            }
        }

        #[derive(Debug)]
        struct ProducerAccount<'a> {
            armed: &'a Cell<bool>,
            probe_entries: &'a Cell<usize>,
            probe_deliveries: &'a Cell<usize>,
            accounting_errors: Cell<usize>,
            armed_releases: Cell<usize>,
            probes: RefCell<Vec<(u64, u64, ControlFlow<()>)>>,
            grants: RefCell<Vec<(u64, u64)>>,
            retained: Cell<u64>,
        }
        impl ScratchAccount for ProducerAccount<'_> {
            fn reserve(
                &self,
                count: u64,
                size: u64,
            ) -> Result<SourceScratchReceipt, ScratchRefusal> {
                let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
                self.retained.set(
                    self.retained
                        .get()
                        .checked_add(bytes)
                        .ok_or(ScratchRefusal)?,
                );
                self.grants.borrow_mut().push((count, size));
                Ok(SourceScratchReceipt::raw())
            }
            fn release(&self, _: ReleaseToken, count: u64, size: u64) {
                {
                    let mut grants = self.grants.borrow_mut();
                    if let Some(position) = grants.iter().position(|entry| *entry == (count, size))
                    {
                        grants.remove(position);
                    } else {
                        self.accounting_errors.set(self.accounting_errors.get() + 1);
                    }
                }
                match count
                    .checked_mul(size)
                    .and_then(|bytes| self.retained.get().checked_sub(bytes))
                {
                    Some(retained) => self.retained.set(retained),
                    None => self.accounting_errors.set(self.accounting_errors.get() + 1),
                }
                if self.armed.get() {
                    self.armed_releases.set(self.armed_releases.get() + 1);
                    let outcome = visit_source_child(&ZeroRoot(self.probe_entries), &mut |_| {
                        self.probe_deliveries.set(self.probe_deliveries.get() + 1);
                        ControlFlow::Continue(())
                    });
                    self.probes.borrow_mut().push((count, size, outcome));
                }
            }
            fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
                Ok(())
            }
        }

        fn project_attestation(
            context: &SourceContext<'_>,
            node: SourceNode<'_>,
            visitor: &mut precision_wire_model::ModelVisitor<'_>,
        ) -> Result<
            precision_wire_model::Projection,
            ModelProjectionError<ObjectModelError<RunAttestationMemberError>>,
        > {
            let ControlFlow::Continue(bytes) =
                model_source_factory_bytes::<crate::RunAttestation>().unwrap()
            else {
                panic!("factory stopped")
            };
            let factory = context.reserve(1, bytes).unwrap();
            let ControlFlow::Continue(bootstrap) =
                prepare_model_source::<crate::RunAttestation>(context).unwrap()
            else {
                panic!("bootstrap stopped")
            };
            drop(factory);
            project_model_source::<crate::RunAttestation>(bootstrap, node, visitor)
        }

        let target = super::super::attestation_occurrences_bytes().unwrap();
        assert_ne!(target, 1);
        let armed = Cell::new(false);
        let probe_entries = Cell::new(0);
        let probe_deliveries = Cell::new(0);
        let consumer_effects = Cell::new(0);
        let member_entries = Cell::new(0);
        let position_entries = Cell::new(0);
        let returned = Cell::new(false);
        let account = ProducerAccount {
            armed: &armed,
            probe_entries: &probe_entries,
            probe_deliveries: &probe_deliveries,
            accounting_errors: Cell::new(0),
            armed_releases: Cell::new(0),
            probes: RefCell::new(Vec::new()),
            grants: RefCell::new(Vec::new()),
            retained: Cell::new(0),
        };
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 1).unwrap();
        let provider = InvalidMember::builder()
            .characters(InvalidCharacters(&armed))
            .member_entries(&member_entries)
            .position_entries(&position_entries)
            .returned(&returned)
            .build();
        let mut result = None;
        let delivered = source_object_root(&provider, &mut |node| {
            let projected = project_attestation(&context, node, &mut |_| {
                consumer_effects.set(consumer_effects.get() + 1);
                ControlFlow::Continue(())
            });
            armed.set(false);
            result = Some(projected);
            ControlFlow::Continue(())
        });
        assert_eq!(delivered, ControlFlow::Continue(()));
        let probes = account.probes.borrow();
        eprintln!(
            "armed releases: {}, probes: {}, stopped probes: {}, target-pair probes: {}, zero-root entries: {}, zero-root deliveries: {}, consumer effects: {}, result: {:?}",
            account.armed_releases.get(),
            probes.len(),
            probes
                .iter()
                .filter(|(_, _, outcome)| outcome.is_break())
                .count(),
            probes
                .iter()
                .filter(|(count, size, _)| (*count, *size) == (1, target))
                .count(),
            probe_entries.get(),
            probe_deliveries.get(),
            consumer_effects.get(),
            result
        );
        assert!(
            account.armed_releases.get() > 0,
            "the invalid character must arm raw release probes"
        );
        assert_eq!(probes.len(), account.armed_releases.get());
        assert!(
            probes.iter().all(|(_, _, outcome)| outcome.is_break()),
            "every release probe must stop"
        );
        assert!(
            probes
                .iter()
                .any(|(count, size, _)| (*count, *size) == (1, target)),
            "the armed interval must include the outer grant pair"
        );
        assert_eq!(
            probe_entries.get(),
            0,
            "the zero-root provider must not be entered"
        );
        assert_eq!(probe_deliveries.get(), 0);
        assert_eq!(consumer_effects.get(), 0);
        drop(probes);
        assert_eq!(account.accounting_errors.get(), 0);
        assert_eq!(member_entries.get(), 1);
        assert_eq!(position_entries.get(), 1);
        assert!(matches!(result, Some(Err(ModelProjectionError::Domain {
            source: ObjectModelError::Members(CollectionSourceError::Element {
                index: 0,
                source: RunAttestationMemberError::Limit {
                    bound: ResourceBound::PassMemory,
                    source: ModelProjectionError::Domain { source: DecimalSourceError::Integer { source, .. } },
                },
            }),
        })) if source.kind() == &std::num::IntErrorKind::InvalidDigit));
        assert_eq!(account.retained.get(), 1);
        assert_eq!(account.grants.borrow().as_slice(), &[(1, 1)]);
        let mut reused = None;
        let mut called = false;
        assert_eq!(
            source_object_root(&EmptyObject, &mut |node| {
                reused = Some(project_attestation(&context, node, &mut |_| {
                    called = true;
                    ControlFlow::Continue(())
                }));
                ControlFlow::Continue(())
            }),
            ControlFlow::Continue(())
        );
        assert!(matches!(
            reused,
            Some(Ok(precision_wire_model::Projection::Completed))
        ));
        assert!(called);
        assert_eq!(account.retained.get(), 1);
        drop(sibling);
        assert_eq!(account.retained.get(), 0);
        assert!(account.grants.borrow().is_empty());
    }

    #[test]
    fn indexed_limit_failure_precedes_later_release_stop() {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let armed = Cell::new(false);
            let attempted = Cell::new(false);
            let member_entries = Cell::new(0);
            let position_entries = Cell::new(0);
            let returned = Cell::new(false);
            let frame_attempted = Cell::new(false);
            let outer_attempted = Cell::new(false);
            let account = Account::builder()
                .capture(capture)
                .armed(&armed)
                .attempted(&attempted)
                .member_returned(&returned)
                .frame_attempted(&frame_attempted)
                .outer_attempted(&outer_attempted)
                .build();
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let provider = InvalidMember::builder()
                .characters(InvalidCharacters(&armed))
                .member_entries(&member_entries)
                .position_entries(&position_entries)
                .returned(&returned)
                .build();
            let mut result = None;
            let delivered = source_object_root(&provider, &mut |node| {
                let SourceNode::Object(object) = node else {
                    panic!("object source expected")
                };
                let mut occurrences = AttestationMembers::new(object);
                result = Some(super::visit(&context, object, &mut occurrences, capture));
                ControlFlow::Continue(())
            });
            assert_eq!(delivered, ControlFlow::Continue(()));
            assert!(attempted.get());
            assert!(frame_attempted.get());
            assert!(outer_attempted.get());
            assert_eq!(member_entries.get(), 1);
            assert_eq!(position_entries.get(), 1);
            assert!(matches!(
                result,
                Some(Err(ObjectModelError::Members(
                    CollectionSourceError::Element {
                        index: 0,
                        source: RunAttestationMemberError::Limit {
                            bound: ResourceBound::PassMemory,
                            source: ModelProjectionError::Domain { .. },
                        },
                    }
                )))
            ));
            assert_eq!(account.retained.get(), 1);
            drop(sibling);
            assert_eq!(account.retained.get(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::InvalidData))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::InvalidData)
        );
    }

    #[test]
    fn earlier_typed_stop_prevents_member_admission_and_source_effects() {
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let armed = Cell::new(false);
            let attempted = Cell::new(false);
            let member_entries = Cell::new(0);
            let position_entries = Cell::new(0);
            let returned = Cell::new(false);
            let frame_attempted = Cell::new(false);
            let outer_attempted = Cell::new(false);
            let account = Account::builder()
                .capture(capture)
                .armed(&armed)
                .attempted(&attempted)
                .member_returned(&returned)
                .frame_attempted(&frame_attempted)
                .outer_attempted(&outer_attempted)
                .build();
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 1).unwrap();
            let attempts = account.attempts.get();
            let provider = InvalidMember::builder()
                .characters(InvalidCharacters(&armed))
                .member_entries(&member_entries)
                .position_entries(&position_entries)
                .returned(&returned)
                .build();
            assert_eq!(capture.capture(), Ok(true));
            let mut result = None;
            let delivered = source_object_root(&provider, &mut |node| {
                let SourceNode::Object(object) = node else {
                    panic!("object source expected")
                };
                let mut occurrences = AttestationMembers::new(object);
                result = Some(super::visit(&context, object, &mut occurrences, capture));
                ControlFlow::Continue(())
            });
            assert_eq!(delivered, ControlFlow::Continue(()));
            assert!(matches!(
                result,
                Some(Ok(precision_wire_model::Projection::Stopped))
            ));
            assert_eq!(account.attempts.get(), attempts);
            assert_eq!(member_entries.get(), 0);
            assert_eq!(position_entries.get(), 0);
            assert!(!armed.get());
            assert!(!attempted.get());
            assert!(!frame_attempted.get());
            assert!(!outer_attempted.get());
            assert_eq!(account.retained.get(), 1);
            drop(sibling);
            assert_eq!(account.retained.get(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}
