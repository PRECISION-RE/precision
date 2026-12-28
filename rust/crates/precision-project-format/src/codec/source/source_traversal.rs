use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::ops::{ControlFlow, Range};

use justjson::parser::Tokenizer;
use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{ProjectionError, SourceNode, SourceVisitor, WireText};

use super::grammar::{ContainerResume, visit_checked_source_from, visit_source_from};
use super::replay_event::ReplayEvent;
use super::replay_token::{ReplayToken, replay_token_at};
use super::{SourceKind, SourceMode};
use crate::codec::SourceError;
use precision_resource_bounds::{MemoryReservation, ScopedMemory};

#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct SourceTraversal<'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized> {
    bytes: &'source [u8],
    memory: &'workspace ScopedMemory<'resources, A>,
    #[builder(default)]
    pub(super) failure: RefCell<Option<SourceError<A::Error, Infallible>>>,
    pub(super) typed_failure: Option<&'workspace precision_wire_model::TypedFailureCapture>,
    checkpoint: Option<&'workspace dyn Fn() -> ControlFlow<()>>,
    #[builder(default)]
    pub(super) verified_document: bool,
    pub(super) claim_text_paths: Option<&'workspace super::ClaimTextPaths<'workspace>>,
    #[builder(default)]
    stopped: Cell<bool>,
    #[builder(default)]
    checkpoint_offset: Cell<Option<usize>>,
    #[builder(name = residency)]
    _residency: MemoryReservation<'workspace, 'resources, A>,
}

pub(super) struct TokenWorkspace<
    'reservation,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    pub(super) owner: &'reservation mut MemoryReservation<'workspace, 'resources, A>,
    additional: u64,
}

impl<A: ResourceAdmission + ?Sized> Drop for TokenWorkspace<'_, '_, '_, A> {
    fn drop(&mut self) {
        if self.additional != 0 {
            let retired = self.owner.shrink(self.additional);
            debug_assert!(retired);
        }
    }
}

impl<'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized>
    SourceTraversal<'source, 'workspace, 'resources, A>
{
    pub(super) fn new(
        bytes: &'source [u8],
        memory: &'workspace ScopedMemory<'resources, A>,
        offset: usize,
        typed_failure: Option<&'workspace precision_wire_model::TypedFailureCapture>,
    ) -> Result<ControlFlow<(), Self>, SourceError<A::Error, Infallible>> {
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let residency = memory.reserve(size_of::<Self>() as u64);
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let residency = residency.map_err(|source| SourceError::Admission { offset, source })?;
        Ok(ControlFlow::Continue(
            Self::builder()
                .bytes(bytes)
                .memory(memory)
                .maybe_typed_failure(typed_failure)
                .residency(residency)
                .build(),
        ))
    }

    pub(super) fn new_checked(
        bytes: &'source [u8],
        memory: &'workspace ScopedMemory<'resources, A>,
        offset: usize,
        typed_failure: &'workspace precision_wire_model::TypedFailureCapture,
        checkpoint: &'workspace dyn Fn() -> ControlFlow<()>,
    ) -> Result<ControlFlow<(), Self>, SourceError<A::Error, Infallible>> {
        let ControlFlow::Continue(mut traversal) =
            Self::new(bytes, memory, offset, Some(typed_failure))?
        else {
            return Ok(ControlFlow::Break(()));
        };
        traversal.checkpoint = Some(checkpoint);
        Ok(ControlFlow::Continue(traversal))
    }

    pub(super) fn claim_texts_at(
        &self,
        content: usize,
    ) -> Option<&super::ClaimTextPaths<'workspace>> {
        self.claim_text_paths
            .filter(|paths| paths.covers(self.bytes, content))
    }

    pub(super) fn verified_scalar_kind(&self, offset: usize) -> Option<SourceKind> {
        if !self.verified_document {
            return None;
        }
        match self.bytes.get(offset).copied()? {
            b'"' => Some(SourceKind::String),
            b'-' | b'0'..=b'9' => Some(SourceKind::Number),
            b'f' | b't' => Some(SourceKind::Boolean),
            b'n' => Some(SourceKind::Null),
            _ => None,
        }
    }

    pub(super) fn has_replay_checkpoint(&self) -> bool {
        self.checkpoint.is_some()
    }

    pub(super) fn plain_text_at(&self, offset: usize) -> Option<&'source str> {
        let body = self.bytes.get(offset..)?.strip_prefix(b"\"")?;
        super::source_text::plain_string_body(body)
    }

    /// Recognizes a structural byte in the previously checked source without reopening a token.
    pub(super) fn verified_punctuation_at(
        &self,
        offset: usize,
        expected: u8,
    ) -> ControlFlow<(), bool> {
        if !self.verified_document || self.bytes.get(offset) != Some(&expected) {
            return ControlFlow::Continue(false);
        }
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<ControlFlow<(), bool>>(),
                size_of::<(&Self, usize)>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        );
        let frame = match bytes.and_then(|bytes| self.reserve(bytes, offset)) {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => {
                let _ = self.refuse(source.into());
                return ControlFlow::Break(());
            }
        };
        let opened = (|| {
            self.checkpoint_at(offset)?;
            // The checked lexer polls on both sides of one punctuation byte.
            if self.checkpoint.is_some() {
                self.checkpoint_at(offset + 1)?;
            }
            ControlFlow::Continue(true)
        })();
        drop(frame);
        if self.failed() {
            ControlFlow::Break(())
        } else {
            opened
        }
    }

    pub(super) fn reserve(
        &self,
        bytes: u64,
        offset: usize,
    ) -> Result<
        ControlFlow<(), MemoryReservation<'workspace, 'resources, A>>,
        precision_wire_model::ProjectionError,
    > {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reservation = self.memory.reserve(bytes);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        match reservation {
            Ok(reservation) => Ok(ControlFlow::Continue(reservation)),
            Err(source) => {
                let _ = self.refuse_admission(offset, source);
                Err(precision_wire_model::ScratchRefusal.into())
            }
        }
    }

    /// Lends verified plain text and its original occurrence through one source frame.
    pub(super) fn visit_verified_plain_text(
        &self,
        offset: usize,
        visitor: &mut SourceVisitor<'_>,
    ) -> Option<ControlFlow<()>> {
        type Frame<'workspace, 'resources, Admission> =
            MemoryReservation<'workspace, 'resources, Admission>;
        type Checkpoint = Result<ControlFlow<()>, ProjectionError>;
        // A refused admission uses the original traversal's idle cause
        // slot. The raw reply has ended by the subsequent checkpoint.
        let admission = size_of::<Result<Frame<'_, '_, A>, A::Error>>()
            .max(size_of::<(Option<Frame<'_, '_, A>>, Checkpoint)>())
            .max(size_of::<Result<bool, ProjectionError>>())
            + size_of::<bool>();
        // Scanning relinquishes its iterator before selecting an endpoint.
        // UTF-8 consumes the terminal slice before returning the text verdict.
        let scan = size_of::<&[u8]>()
            + size_of::<std::slice::Iter<'_, u8>>().max(size_of::<Option<usize>>());
        let decode = size_of::<&[u8]>().max(size_of::<Result<&str, std::str::Utf8Error>>());
        let deliver = size_of::<(&str, ControlFlow<()>)>().max(size_of::<SourceNode<'_>>());
        let reading = size_of::<Frame<'_, '_, A>>() + scan.max(decode).max(deliver);
        let delivery = size_of::<Frame<'_, '_, A>>() + deliver;
        let phase = admission.max(reading);
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[size_of::<(&Self, usize, &mut SourceVisitor<'_>)>(), phase],
        );
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(source) => return Some(self.refuse(source.into())),
        };
        match precision_wire_model::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Some(ControlFlow::Break(())),
            Err(source) => return Some(self.refuse(source.into())),
        }
        let mut tentative = false;
        let frame = match self.memory.reserve(bytes) {
            Ok(frame) => Some(frame),
            Err(source) => {
                let mut failure = self.failure.borrow_mut();
                if failure.is_none() {
                    *failure = Some(SourceError::Admission { offset, source });
                    tentative = true;
                }
                None
            }
        };
        let checked = precision_wire_model::projection_checkpoint();
        if tentative {
            // Keep the original second checkpoint ahead of the raw refusal.
            // Selecting a refusal marks the already populated source slot.
            let keep = matches!(checked, Ok(ControlFlow::Continue(())))
                && self
                    .typed_failure
                    .is_none_or(|capture| matches!(capture.capture(), Ok(true)));
            if !keep {
                *self.failure.borrow_mut() = None;
            }
        }
        let mut frame = match checked {
            Ok(ControlFlow::Continue(())) => match frame {
                Some(frame) => frame,
                None => return Some(ControlFlow::Break(())),
            },
            Ok(ControlFlow::Break(())) => return Some(ControlFlow::Break(())),
            Err(source) => {
                drop(frame);
                return Some(self.refuse(source.into()));
            }
        };
        let released = frame.shrink((phase - reading) as u64);
        debug_assert!(released);
        let Some(text) = self.plain_text_at(offset) else {
            drop(frame);
            return self.failed().then_some(ControlFlow::Break(()));
        };
        let released = frame.shrink((reading - delivery) as u64);
        debug_assert!(released);
        if self.checkpoint_at(offset).is_break() {
            return Some(ControlFlow::Break(()));
        }
        let outcome = visitor(SourceNode::Text(WireText::Utf8(text)));
        drop(frame);
        Some(if self.failed() {
            ControlFlow::Break(())
        } else {
            outcome
        })
    }

    pub(super) fn refuse_admission(&self, offset: usize, source: A::Error) -> ControlFlow<()> {
        self.refuse(SourceError::Admission { offset, source })
    }

    pub(super) fn replay(
        &self,
        offset: usize,
        visitor: &mut impl FnMut(ReplayEvent<'source>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.replay_span(offset, None, visitor).map_continue(|_| ())
    }

    pub(super) fn finish_container(
        &self,
        span: Range<usize>,
        object: bool,
    ) -> ControlFlow<(), usize> {
        self.replay_span(
            span.start,
            Some(ContainerResume { span, object }),
            &mut |_| ControlFlow::Continue(()),
        )
        .map_continue(|span| span.end)
    }

    fn replay_span(
        &self,
        offset: usize,
        resume: Option<ContainerResume>,
        visitor: &mut impl FnMut(ReplayEvent<'source>) -> ControlFlow<()>,
    ) -> ControlFlow<(), Range<usize>> {
        if self.failed() {
            return ControlFlow::Break(());
        }
        #[expect(clippy::size_of_ref, reason = "the account holds the borrow itself")]
        let frame_bytes = size_of::<ReplayEvent<'_>>()
            + size_of::<Result<std::ops::Range<usize>, SourceError<A::Error, Infallible>>>()
            + 2 * size_of::<Option<ContainerResume>>()
            + size_of_val(&visitor);
        let Ok(ControlFlow::Continue(_frame)) = self.reserve(frame_bytes as u64, offset) else {
            return ControlFlow::Break(());
        };
        let mut deliver = |event: ReplayEvent<'source>| {
            let consumed = visitor(event);
            Ok::<_, Infallible>(if self.failed() {
                ControlFlow::Break(())
            } else {
                consumed
            })
        };
        let outcome = if let Some(checkpoint) = self.checkpoint {
            let checked = visit_checked_source_from(
                self.bytes,
                self.memory,
                SourceMode::Subvalue { offset },
                resume,
                &mut || match checkpoint() {
                    ControlFlow::Continue(()) => Ok(()),
                    ControlFlow::Break(()) => {
                        Err(super::checked_checkpoint_stop::CheckedCheckpointStop)
                    }
                },
                &mut |event| deliver(event.into()),
            );
            match checked {
                Ok(span) => Ok(span),
                Err(error) => match error.separate_checkpoint() {
                    Ok(error) => Err(error),
                    Err((position, _)) => {
                        self.checkpoint_offset.set(Some(position));
                        self.stopped.set(true);
                        return ControlFlow::Break(());
                    }
                },
            }
        } else {
            visit_source_from(
                self.bytes,
                self.memory,
                SourceMode::Subvalue { offset },
                resume,
                &mut |event| deliver(event.into()),
            )
        };
        match outcome {
            Ok(span) => ControlFlow::Continue(span),
            Err(SourceError::Stopped { .. }) => ControlFlow::Break(()),
            Err(error) => {
                let _ = self.refuse(error);
                ControlFlow::Break(())
            }
        }
    }

    pub(super) fn token_workspace_bytes(
        &self,
    ) -> Result<u64, precision_wire_model::ProjectionError> {
        self.token_workspace_for::<ReplayToken<'source>>(
            size_of::<MemoryReservation<'_, '_, A>>(),
            0,
        )
    }

    pub(super) fn token_kind_workspace_bytes(
        &self,
    ) -> Result<u64, precision_wire_model::ProjectionError> {
        self.token_workspace_for::<SourceKind>(size_of::<MemoryReservation<'_, '_, A>>(), 0)
    }

    #[expect(
        clippy::unused_self,
        reason = "the callers size their frames through the traversal they hold"
    )]
    fn token_workspace_for<Projected>(
        &self,
        ownership: usize,
        projection: usize,
    ) -> Result<u64, precision_wire_model::ProjectionError> {
        type Original<'source> =
            Option<Result<(Range<usize>, justjson::parser::Token<'source>), justjson::Error>>;
        type Checked<'source> = Result<
            Option<(Range<usize>, justjson::CheckedToken<'source>)>,
            justjson::CheckedTokenError<super::checked_checkpoint_stop::CheckedCheckpointStop>,
        >;
        // The input slice moves into the tokenizer before the lexical result
        // is selected. That result then moves into the traversal's reply.
        let lexical = size_of::<Original<'source>>().max(size_of::<Checked<'source>>());
        let outcome = size_of::<SourceError<A::Error, Infallible>>();
        let token = size_of::<(Range<usize>, ReplayToken<'source>)>();
        let replay = size_of::<ControlFlow<(), Option<(Range<usize>, Projected)>>>();
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<Tokenizer<'source, false>>(),
                size_of::<&[u8]>()
                    .max(lexical)
                    .max(outcome)
                    .max(token)
                    .max(replay),
                size_of::<usize>(),
                ownership,
                projection,
            ],
        )
    }

    pub(super) fn read_token(
        &self,
        offset: usize,
    ) -> ControlFlow<(), Option<(Range<usize>, ReplayToken<'source>)>> {
        let frame = match self
            .token_workspace_bytes()
            .and_then(|bytes| self.reserve(bytes, offset))
        {
            Ok(ControlFlow::Continue(frame)) => frame,
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => {
                let _ = self.refuse(source.into());
                return ControlFlow::Break(());
            }
        };
        let outcome = self.read_token_in_frame(offset);
        drop(frame);
        if self.failed() {
            ControlFlow::Break(())
        } else {
            outcome
        }
    }

    /// Admits each projected token on the reservation already held by its child scan.
    pub(super) fn read_token_with_residency<Projected>(
        &self,
        offset: usize,
        owner: &mut MemoryReservation<'workspace, 'resources, A>,
        project: impl FnOnce(ReplayToken<'source>) -> Projected,
    ) -> ControlFlow<(), Option<(Range<usize>, Projected)>> {
        let bytes = self.token_workspace_for::<Projected>(
            size_of::<TokenWorkspace<'_, '_, '_, A>>(),
            size_of_val(&project),
        );
        let workspace =
            match bytes.and_then(|bytes| self.borrow_token_workspace(owner, bytes, offset)) {
                Ok(ControlFlow::Continue(frame)) => frame,
                Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                Err(source) => {
                    let _ = self.refuse(source.into());
                    return ControlFlow::Break(());
                }
            };
        let outcome = self.project_token_in_frame(offset, project);
        drop(workspace);
        if self.failed() {
            ControlFlow::Break(())
        } else {
            outcome
        }
    }

    pub(super) fn borrow_token_workspace<'reservation>(
        &self,
        owner: &'reservation mut MemoryReservation<'workspace, 'resources, A>,
        bytes: u64,
        offset: usize,
    ) -> Result<
        ControlFlow<(), TokenWorkspace<'reservation, 'workspace, 'resources, A>>,
        precision_wire_model::ProjectionError,
    > {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let admitted = owner.grow(bytes);
        let workspace = TokenWorkspace {
            owner,
            additional: if admitted.is_ok() { bytes } else { 0 },
        };
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if let Err(source) = admitted {
            let _ = self.refuse_admission(offset, source);
            return Err(precision_wire_model::ScratchRefusal.into());
        }
        Ok(ControlFlow::Continue(workspace))
    }

    /// The caller's original reservation owns this tokenizer and its return storage.
    pub(super) fn read_token_in_frame(
        &self,
        offset: usize,
    ) -> ControlFlow<(), Option<(Range<usize>, ReplayToken<'source>)>> {
        self.project_token_in_frame(offset, std::convert::identity)
    }

    /// Transfers a boundary's coordinates and shape after retiring its lexical token.
    pub(super) fn read_token_kind_in_frame(
        &self,
        offset: usize,
    ) -> ControlFlow<(), Option<(Range<usize>, SourceKind)>> {
        self.project_token_in_frame(offset, |token| token.kind())
    }

    /// Projects one token under the caller's reservation at its original byte offset.
    fn project_token_in_frame<Projected>(
        &self,
        offset: usize,
        project: impl FnOnce(ReplayToken<'source>) -> Projected,
    ) -> ControlFlow<(), Option<(Range<usize>, Projected)>> {
        match replay_token_at(self.bytes, offset, self.checkpoint) {
            Ok(token) => ControlFlow::Continue(token.map(|(span, token)| (span, project(token)))),
            Err(error) => match error.separate_checkpoint() {
                Ok(error) => self.refuse(error).map_continue(|()| None),
                Err((location, _)) => {
                    self.checkpoint_offset.set(Some(location));
                    self.stopped.set(true);
                    ControlFlow::Break(())
                }
            },
        }
    }

    pub(super) fn check_buffered_depth(&self, offset: usize, depth: usize) -> ControlFlow<()> {
        if self.failed() {
            return ControlFlow::Break(());
        }
        if depth >= super::buffered::BUFFERED_RECURSION_LIMIT {
            self.refuse(SourceError::BufferedDepth {
                offset,
                consumed: depth,
                limit: super::buffered::BUFFERED_RECURSION_LIMIT,
            })
        } else {
            ControlFlow::Continue(())
        }
    }

    pub(super) fn acquire_buffered(&self, offset: usize, consumed_depth: usize) -> ControlFlow<()> {
        self.replay(offset, &mut |event| {
            if matches!(
                event.token.kind(),
                super::SourceKind::Array | super::SourceKind::Object
            ) {
                let depth = consumed_depth + event.depth + 1;
                if self
                    .check_buffered_depth(event.span.start, depth)
                    .is_break()
                {
                    return ControlFlow::Break(());
                }
            }
            ControlFlow::Continue(())
        })
    }

    pub(super) fn refuse(&self, error: SourceError<A::Error, Infallible>) -> ControlFlow<()> {
        let mut first = self.failure.borrow_mut();
        if first.is_none()
            && self
                .typed_failure
                .is_none_or(|capture| matches!(capture.capture(), Ok(true)))
        {
            *first = Some(error);
        }
        ControlFlow::Break(())
    }

    pub(super) fn failed(&self) -> bool {
        self.failure.borrow().is_some() || self.stopped.get()
    }

    pub(super) fn checkpoint_at(&self, offset: usize) -> ControlFlow<()> {
        if self.failed() {
            return ControlFlow::Break(());
        }
        if let Some(checkpoint) = self.checkpoint
            && checkpoint().is_break()
        {
            self.checkpoint_offset.set(Some(offset));
            self.stopped.set(true);
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }

    pub(super) fn checkpoint_offset(&self) -> Option<usize> {
        self.checkpoint_offset.get()
    }
}

#[cfg(test)]
mod structure_tests {
    use super::SourceTraversal;
    use crate::codec::{SourceError, SourceStructureError};
    use precision_resource_bounds::ScopedMemory;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use std::ops::ControlFlow;

    #[test]
    fn a_checked_verified_opening_keeps_both_lexical_checkpoints() {
        let bounds = ResourceBounds::default();
        for stop in [Some(1), Some(2), None] {
            let memory = ScopedMemory::new(&bounds);
            let calls = std::cell::Cell::new(0);
            let checkpoint = || {
                let call = calls.get() + 1;
                calls.set(call);
                if stop == Some(call) {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            };
            precision_wire_model::with_typed_failure_scope(|capture| {
                let ControlFlow::Continue(mut traversal) =
                    SourceTraversal::new_checked(b" []", &memory, 1, capture, &checkpoint).unwrap()
                else {
                    panic!("the checked traversal fits its original account");
                };
                traversal.verified_document = true;
                assert_eq!(
                    traversal.verified_punctuation_at(0, b'['),
                    ControlFlow::Continue(false)
                );
                let result = traversal.verified_punctuation_at(1, b'[');
                if let Some(offset) = stop {
                    assert_eq!(result, ControlFlow::Break(()));
                    assert_eq!(traversal.checkpoint_offset(), Some(offset));
                } else {
                    assert_eq!(result, ControlFlow::Continue(true));
                    assert_eq!(traversal.checkpoint_offset(), None);
                }
                assert_eq!(calls.get(), stop.unwrap_or(2));
                Ok::<(), std::convert::Infallible>(())
            })
            .unwrap();
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn a_verified_opening_checks_the_original_admission_at_its_own_offset() {
        let traversal_bytes = size_of::<SourceTraversal<'_, '_, '_, ResourceBounds>>() as u64;
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(traversal_bytes)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let ControlFlow::Continue(mut traversal) =
            SourceTraversal::new(b" []", &memory, 1, None).unwrap()
        else {
            panic!("the original traversal fits its capacity");
        };
        traversal.verified_document = true;
        assert_eq!(
            traversal.verified_punctuation_at(1, b'['),
            ControlFlow::Break(())
        );
        let first = traversal.failure.borrow_mut().take().unwrap();
        assert!(matches!(first, SourceError::Admission {
            offset: 1,
            source: ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit, attempted },
        } if limit == traversal_bytes && attempted > limit));
        drop(traversal);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn verified_plain_text_keeps_its_original_offset_and_admission_failure() {
        use precision_wire_model::{SourceNode, WireText};

        let traversal_bytes = size_of::<SourceTraversal<'_, '_, '_, ResourceBounds>>() as u64;
        for limit in [traversal_bytes, u64::MAX] {
            let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
            let memory = ScopedMemory::new(&bounds);
            let ControlFlow::Continue(mut traversal) =
                SourceTraversal::new(b" \"tag\"", &memory, 1, None).unwrap()
            else {
                panic!("the original traversal fits its capacity");
            };
            traversal.verified_document = true;
            let mut delivered = false;
            let result = traversal.visit_verified_plain_text(1, &mut |node| {
                assert!(matches!(node, SourceNode::Text(WireText::Utf8("tag"))));
                delivered = true;
                ControlFlow::Continue(())
            });
            if limit == traversal_bytes {
                assert_eq!(result, Some(ControlFlow::Break(())));
                assert!(!delivered);
                let first = traversal.failure.borrow_mut().take().unwrap();
                assert!(matches!(first, SourceError::Admission {
                    offset: 1, source: ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory, limit: actual, attempted,
                    },
                } if actual == limit && attempted > limit));
            } else {
                assert_eq!(result, Some(ControlFlow::Continue(())));
                assert!(delivered);
                assert!(traversal.failure.borrow().is_none());
            }
            drop(traversal);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn verified_plain_text_retires_its_refusal_when_the_checkpoint_selects_an_earlier_cause() {
        use precision_resource_bounds::{
            DiagnosticContinuation, DiagnosticReservations, ResourceAdmission,
        };
        use precision_wire_model::{TypedFailureBoundaryError, TypedFailureCapture};

        struct StopOnRefusal<'capture> {
            bounds: ResourceBounds,
            capture: &'capture TypedFailureCapture,
        }

        impl ResourceAdmission for StopOnRefusal<'_> {
            type Error = ResourceBoundError;
            type Registration = ();

            fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
                cause
            }

            fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
                self.bounds.check(bound, attempted)
            }

            fn checked_total(
                &self,
                bound: ResourceBound,
                current: u64,
                additional: u64,
            ) -> Result<u64, Self::Error> {
                let result = self.bounds.checked_total(bound, current, additional);
                if result.is_err() {
                    assert_eq!(self.capture.capture(), Ok(true));
                }
                result
            }

            fn admit_source_scratch(
                &self,
                current: u64,
                additional: u64,
                registration: &mut (),
            ) -> Result<(), Self::Error> {
                self.admit_live_memory(current, additional, registration)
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

        let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
            let capacity = size_of::<SourceTraversal<'_, '_, '_, StopOnRefusal<'_>>>() as u64;
            let admission = StopOnRefusal {
                bounds: ResourceBounds::builder()
                    .pass_memory_bytes(capacity)
                    .build(),
                capture,
            };
            let memory = ScopedMemory::new(&admission);
            let ControlFlow::Continue(mut traversal) =
                SourceTraversal::new(b" \"tag\"", &memory, 1, Some(capture)).unwrap()
            else {
                panic!("the original traversal fits its capacity");
            };
            traversal.verified_document = true;
            let result = traversal
                .visit_verified_plain_text(1, &mut |_| panic!("the original cause stops delivery"));
            assert_eq!(result, Some(ControlFlow::Break(())));
            assert!(traversal.failure.borrow().is_none());
            assert_eq!(memory.retained_bytes(), capacity);
            drop(traversal);
            assert_eq!(memory.retained_bytes(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(
            stopped,
            Err(TypedFailureBoundaryError::Operation(cause)) if cause.kind() == std::io::ErrorKind::Interrupted
        ));
    }

    #[test]
    fn later_internal_refusal_cannot_replace_an_original_lexical_or_admission_cause() {
        let traversal_bytes = size_of::<SourceTraversal<'_, '_, '_, ResourceBounds>>() as u64;
        for limit in [traversal_bytes, u64::MAX] {
            let mut bounds = ResourceBounds::default();
            bounds.set_limit(ResourceBound::PassMemory, limit);
            let memory = ScopedMemory::new(&bounds);
            let bytes = if limit == traversal_bytes {
                b"[]".as_slice()
            } else {
                b"[x]".as_slice()
            };
            let ControlFlow::Continue(traversal) =
                SourceTraversal::new(bytes, &memory, 0, None).unwrap()
            else {
                panic!("unexpected source stop");
            };
            assert!(
                traversal
                    .replay(0, &mut |_| ControlFlow::Continue(()))
                    .is_break()
            );
            assert!(
                traversal
                    .refuse(SourceStructureError::MissingMemberName { offset: 19 }.into())
                    .is_break()
            );
            let first = traversal.failure.borrow_mut().take().unwrap();
            if limit == traversal_bytes {
                assert!(
                    matches!(first, SourceError::Admission { offset: 0, source: ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted } } if actual == limit && attempted > limit)
                );
            } else {
                assert!(matches!(first, SourceError::Lexical { offset: 1, .. }));
            }
            drop(traversal);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}
