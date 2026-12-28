use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::fmt;
use std::ops::{ControlFlow, Range};

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_wire_model::{
    ModelProjectionError, Projection, ProjectionError, SourceContext, SourceNode, SourcePosition,
    project_source_in,
};

use super::charged_pass::ChargedPass;
use super::checked_checkpoint_stop::CheckedCheckpointStop;
use super::checked_event_visitor::CheckedEventVisitor;
use super::checked_source_checkpoint::{
    CheckedSourceCheckpoint, SourceCheckpoint, SourceCheckpointStatus,
};
use super::source_consumer::SourceConsumer;
use super::source_cursor::SourceCursor;
use super::source_pass_context::SourcePassContext;
use super::source_traversal::SourceTraversal;
use super::{SourceMode, visit_checked_source, visit_source};
use crate::codec::{ModelSourceError, SourceError};
use precision_resource_bounds::ScopedMemory;

mod model_visitor;
mod scanned_span;
use super::{ModelFlow, SourceFlow};
pub(in crate::codec) use scanned_span::ScannedSourceSpan;

#[derive(Clone, Copy)]
struct ModelReplayOrigin<'paths> {
    offset: usize,
    consumed_depth: usize,
    claim_text_paths: Option<&'paths super::ClaimTextPaths<'paths>>,
}

impl ModelReplayOrigin<'_> {
    const fn at(offset: usize, consumed_depth: usize) -> Self {
        Self {
            offset,
            consumed_depth,
            claim_text_paths: None,
        }
    }
}

type ModelReplayState<'call, Document, Visitor, Direct, Admission, Domain, Caller, Checkpoint> = (
    &'call Document,
    ModelReplayOrigin<'call>,
    &'call mut Visitor,
    &'call mut Direct,
    &'call mut Option<ModelSourceError<Admission, Domain, Caller, Checkpoint>>,
);
type ReportedModelResult = Result<Projection, model_visitor::ReportedModelFailure>;

pub(in crate::codec) struct InertMemberCheckpoints<'scope, C: std::error::Error + 'static> {
    position: Cell<SourcePosition>,
    caller: Option<SourceCheckpoint<'scope, C>>,
    capture: &'scope precision_wire_model::TypedFailureCapture,
}

impl<C: std::error::Error + 'static> InertMemberCheckpoints<'_, C> {
    pub(in crate::codec) fn check(
        &self,
        position: Option<SourcePosition>,
    ) -> Result<ControlFlow<()>, ProjectionError> {
        use precision_wire_model::projection_checkpoint;

        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let observed = self.check_caller(position.unwrap_or_else(|| self.position.get()));
        let projected = projection_checkpoint()?;
        Ok(if projected.is_break() {
            projected
        } else {
            observed
        })
    }

    fn check_caller(&self, position: SourcePosition) -> ControlFlow<()> {
        match self.caller.as_ref().map_or(
            SourceCheckpointStatus::Continue,
            SourceCheckpoint::check_status,
        ) {
            SourceCheckpointStatus::Continue => ControlFlow::Continue(()),
            SourceCheckpointStatus::Stopped => ControlFlow::Break(()),
            SourceCheckpointStatus::Selected => {
                // A selected caller cause stops this scope. Its position
                // replaces the default that no continuing check can use.
                self.position.set(position);
                ControlFlow::Break(())
            }
        }
    }

    fn take_failure(&self) -> Option<(usize, C)> {
        self.caller
            .as_ref()?
            .take_failure()
            .map(|error| (self.position.get().value(), error))
    }

    pub(in crate::codec) fn admit_empty<A, Domain>(
        &self,
        memory: &ScopedMemory<'_, A>,
    ) -> Result<ControlFlow<()>, ModelSourceError<A::Error, Domain, Infallible, C>>
    where
        A: ResourceAdmission + ?Sized,
        Domain: std::error::Error + 'static,
    {
        let Err(source) = memory.admit_entries(0) else {
            return Ok(ControlFlow::Continue(()));
        };
        // Select the original entry refusal while its provider's account
        // is still live. Reclaiming the shared ledger can run a drop hook.
        if !self
            .capture
            .capture()
            .map_err(ModelProjectionError::<Domain>::from)?
        {
            return Ok(ControlFlow::Break(()));
        }
        Err(ModelSourceError::Source {
            source: SourceError::Admission {
                offset: self.position.get().value(),
                source,
            },
        })
    }
}

struct ReclaimAdmittedSource<'workspace, 'resources, A: ResourceAdmission + ?Sized>(
    &'workspace ScopedMemory<'resources, A>,
);

impl<A: ResourceAdmission + ?Sized> Drop for ReclaimAdmittedSource<'_, '_, A> {
    fn drop(&mut self) {
        self.0.reclaim_shared();
    }
}

fn scan_with_source_checkpoint<'source, A, C, Failure>(
    bytes: &'source [u8],
    memory: &ScopedMemory<'_, A>,
    mode: SourceMode,
    checkpoint: &dyn Fn() -> Result<(), C>,
    capture: &precision_wire_model::TypedFailureCapture,
    visitor: &mut CheckedEventVisitor<'_, 'source>,
    mut report: impl FnMut(SourceError<A::Error, Infallible, C>) -> Failure,
) -> Result<ControlFlow<(), Range<usize>>, Failure>
where
    A: ResourceAdmission + ?Sized,
    C: std::error::Error + 'static,
{
    let start = match mode {
        SourceMode::Document => 0,
        SourceMode::Subvalue { offset } => offset,
    };
    let ControlFlow::Continue(checked) =
        super::checked_source_checkpoint::CheckedSourceCheckpoint::new(
            checkpoint, capture, memory, start,
        )
        .map_err(&mut report)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    scan_with_admitted_checkpoint(
        bytes,
        memory,
        mode,
        checked.admitted_checkpoint(),
        visitor,
        report,
    )
}

fn scan_with_admitted_checkpoint<'source, A, C, Failure>(
    bytes: &'source [u8],
    memory: &ScopedMemory<'_, A>,
    mode: SourceMode,
    checked: &super::checked_source_checkpoint::SourceCheckpoint<'_, C>,
    visitor: &mut CheckedEventVisitor<'_, 'source>,
    mut report: impl FnMut(SourceError<A::Error, Infallible, C>) -> Failure,
) -> Result<ControlFlow<(), Range<usize>>, Failure>
where
    A: ResourceAdmission + ?Sized,
    C: std::error::Error + 'static,
{
    let check = || checked.check();
    let result = visit_checked_source(
        bytes,
        memory,
        mode,
        &mut || match check() {
            ControlFlow::Continue(()) => Ok(()),
            ControlFlow::Break(()) => Err(CheckedCheckpointStop),
        },
        &mut |event| Ok::<_, Infallible>(visitor(event, &check)),
    );
    let error = match result {
        Ok(span) => return Ok(ControlFlow::Continue(span)),
        Err(error) => error,
    };
    let (offset, stopped) = match error.separate_checkpoint() {
        Err((offset, _)) => (offset, None),
        Ok(error @ SourceError::Stopped { offset }) => (offset, Some(error)),
        Ok(error) => return Err(report(error.with_checkpoint_error())),
    };
    if let Some(source) = checked.take_failure() {
        return Err(report(SourceError::Checkpoint { offset, source }));
    }
    match precision_wire_model::projection_checkpoint() {
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Err(source) => Err(report(SourceError::from(source))),
        Ok(ControlFlow::Continue(())) => match stopped {
            Some(error) => Err(report(error.with_checkpoint_error())),
            None => Err(report(SourceError::UnreportedTypedFailure)),
        },
    }
}

/// Complete immutable JSON source with scoped, replayable structural access.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub struct SourceDocument<
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    C: std::error::Error + 'static = Infallible,
> {
    pub(in crate::codec) bytes: &'source [u8],
    pub(in crate::codec) memory: &'workspace ScopedMemory<'resources, A>,
    pub(super) span: Range<usize>,
    pub(in crate::codec) checkpoint: Option<&'workspace dyn Fn() -> Result<(), C>>,
}

pub(in crate::codec) type ProvedTextVisitor<'call, Failure> =
    dyn FnMut(precision_wire_model::WireText<'_>) -> Result<ControlFlow<()>, Failure> + 'call;
pub(in crate::codec) type ProvedTextReplay<'call, Failure> = dyn Fn(
        precision_wire_model::SourcePosition,
        Option<&super::ObservedCheckedString<'_>>,
        u64,
        &mut ProvedTextVisitor<'_, Failure>,
    ) -> Result<ControlFlow<()>, Failure>
    + 'call;

struct ProvedTextSource<
    'call,
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    C: std::error::Error + 'static,
> {
    document: &'call SourceDocument<'source, 'workspace, 'resources, A, C>,
    account: &'call ChargedPass<'call, 'workspace, 'resources, A, ()>,
    context: &'call SourceContext<'call>,
    checkpoint: Option<&'call super::checked_source_checkpoint::SourceCheckpoint<'call, C>>,
    checkpoint_offset: &'call Cell<usize>,
}

impl<A: ResourceAdmission + ?Sized, C: std::error::Error + 'static> fmt::Debug
    for SourceDocument<'_, '_, '_, A, C>
{
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SourceDocument")
            .field("span", &self.span)
            .finish_non_exhaustive()
    }
}

impl<'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized>
    SourceDocument<'source, 'workspace, 'resources, A, Infallible>
{
    /// Validates the whole source, including ignored nested content and trailing bytes.
    ///
    /// # Errors
    /// Original lexical, grammar, resource or allocation refusal.
    pub fn parse(
        bytes: &'source [u8],
        memory: &'workspace ScopedMemory<'resources, A>,
    ) -> Result<Self, SourceError<A::Error, Infallible>> {
        let span = Self::scan_document(bytes, memory)?;
        Ok(Self::from_scanned_span(bytes, memory, span))
    }

    pub(in crate::codec) fn parse_after_scan<
        Span: ScannedSourceSpan,
        Observation,
        Prepared,
        Failure,
    >(
        bytes: &'source [u8],
        memory: &'workspace ScopedMemory<'resources, A>,
        observation: (
            Observation,
            impl FnMut(&mut Observation, &super::SourceEvent<'source>),
        ),
        prepare: impl FnOnce(
            &'source [u8],
            &'workspace ScopedMemory<'resources, A>,
            &Span,
            Observation,
        ) -> Result<ControlFlow<(), Prepared>, Failure>,
        scan_failure: impl FnOnce(SourceError<A::Error, Infallible>) -> Failure,
    ) -> Result<ControlFlow<(), (Self, Prepared)>, Failure> {
        Ok(
            Self::scan_and_prepare(bytes, memory, observation, prepare, scan_failure)?
                .map_continue(|(span, prepared)| {
                    (
                        Self::from_scanned_span(bytes, memory, span.range()),
                        prepared,
                    )
                }),
        )
    }

    pub(in crate::codec) fn scan_and_prepare<
        Span: ScannedSourceSpan,
        Observation,
        Prepared,
        Failure,
    >(
        bytes: &'source [u8],
        memory: &'workspace ScopedMemory<'resources, A>,
        observation: (
            Observation,
            impl FnMut(&mut Observation, &super::SourceEvent<'source>),
        ),
        prepare: impl FnOnce(
            &'source [u8],
            &'workspace ScopedMemory<'resources, A>,
            &Span,
            Observation,
        ) -> Result<ControlFlow<(), Prepared>, Failure>,
        scan_failure: impl FnOnce(SourceError<A::Error, Infallible>) -> Failure,
    ) -> Result<ControlFlow<(), (Span, Prepared)>, Failure> {
        let (mut observation, mut observe) = observation;
        let span = visit_source(bytes, memory, SourceMode::Document, &mut |event| {
            observe(&mut observation, &event);
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        })
        .and_then(|span| Span::from_range(span).ok_or(SourceError::UnreportedTypedFailure))
        .map_err(scan_failure)?;
        Ok(prepare(bytes, memory, &span, observation)?.map_continue(|prepared| (span, prepared)))
    }

    fn scan_document(
        bytes: &'source [u8],
        memory: &'workspace ScopedMemory<'resources, A>,
    ) -> Result<Range<usize>, SourceError<A::Error, Infallible>> {
        visit_source(bytes, memory, SourceMode::Document, &mut |_| {
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        })
    }

    pub(in crate::codec) fn from_scanned_span(
        bytes: &'source [u8],
        memory: &'workspace ScopedMemory<'resources, A>,
        span: Range<usize>,
    ) -> Self {
        Self::builder()
            .bytes(bytes)
            .memory(memory)
            .span(span)
            .build()
    }

    pub(in crate::codec) fn into_scanned_parts(self) -> (&'source [u8], Range<usize>) {
        (self.bytes, self.span)
    }
}

impl<'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized, C: std::error::Error + 'static>
    SourceDocument<'source, 'workspace, 'resources, A, C>
{
    /// Validates the complete source with the caller's original checkpoint.
    ///
    /// # Errors
    /// Original checkpoint, lexical, grammar or resource refusal.
    pub fn parse_checked(
        bytes: &'source [u8],
        memory: &'workspace ScopedMemory<'resources, A>,
        checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    ) -> Result<ControlFlow<(), Self>, SourceError<A::Error, Infallible, C>> {
        if Self::start_checked_parse(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(
            Self::parse_checked_started(bytes, memory, checkpoint, &mut |_, _| {
                ControlFlow::Continue(())
            })?
            .map_continue(|(document, _reservation)| document),
        )
    }

    pub(in crate::codec) fn start_checked_parse(
        checkpoint: &dyn Fn() -> Result<(), C>,
    ) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible, C>> {
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let initial_checkpoint = checkpoint();
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        initial_checkpoint.map_err(|source| SourceError::Checkpoint { offset: 0, source })?;
        Ok(ControlFlow::Continue(()))
    }

    /// Scans after the initial checkpoint, retaining the completed document's reservation.
    /// The caller admits any observer state.
    pub(in crate::codec) fn parse_checked_started(
        bytes: &'source [u8],
        memory: &'workspace ScopedMemory<'resources, A>,
        checkpoint: &'workspace dyn Fn() -> Result<(), C>,
        visitor: &mut CheckedEventVisitor<'_, 'source>,
    ) -> SourceFlow<
        (
            Self,
            precision_resource_bounds::MemoryReservation<'workspace, 'resources, A>,
        ),
        A::Error,
        C,
    > {
        let reservation_bytes =
            size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>();
        let retained_bytes = size_of::<Self>() + reservation_bytes;
        let scanner_reply =
            size_of::<Result<ControlFlow<(), Range<usize>>, CheckedCheckpointStop>>();
        let boundary_reply = size_of::<
            Result<
                ControlFlow<(), Range<usize>>,
                precision_wire_model::TypedFailureBoundaryError<CheckedCheckpointStop>,
            >,
        >();
        // The boundary consumes the scanner verdict before returning its
        // own. An original scanner failure keeps its separate owner.
        let scan_reply = scanner_reply.max(boundary_reply);
        let scan_bytes = size_of::<precision_wire_model::TypedFailureCapture>()
            + size_of::<Option<SourceError<A::Error, Infallible, C>>>()
            + size_of::<&mut Option<SourceError<A::Error, Infallible, C>>>()
            + scan_reply
            + size_of::<&[u8]>()
            + size_of::<&ScopedMemory<'_, A>>()
            + size_of::<&dyn Fn() -> Result<(), C>>()
            + reservation_bytes;
        let result_bytes = size_of::<
            Result<
                ControlFlow<
                    (),
                    (
                        Self,
                        precision_resource_bounds::MemoryReservation<'_, '_, A>,
                    ),
                >,
                SourceError<A::Error, Infallible, C>,
            >,
        >();
        let scope_bytes = scan_bytes.max(result_bytes);
        let scope = memory.reserve(scope_bytes as u64);
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let scope = scope.map_err(|source| SourceError::Admission { offset: 0, source })?;
        let mut failure = None;
        // Pass only a stop marker through the boundary. The source scanner reports the
        // selected cause into this admitted slot before returning.
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            scan_with_source_checkpoint(
                bytes,
                memory,
                SourceMode::Document,
                checkpoint,
                capture,
                visitor,
                |source| {
                    failure = Some(source);
                    CheckedCheckpointStop
                },
            )
        });
        let parsed = match outcome {
            Ok(parsed) => parsed,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(_)) => {
                return Err(match failure {
                    Some(source) => source,
                    None => SourceError::UnreportedTypedFailure,
                });
            }
            Err(precision_wire_model::TypedFailureBoundaryError::Unreported) => {
                return Err(SourceError::UnreportedTypedFailure);
            }
        };
        let mut result = Ok(parsed.map_continue(|span| {
            let document = Self::builder()
                .bytes(bytes)
                .memory(memory)
                .span(span)
                .checkpoint(checkpoint)
                .build();
            (document, scope)
        }));
        if let Ok(ControlFlow::Continue((_, reservation))) = &mut result {
            let released = reservation.shrink((scope_bytes - retained_bytes) as u64);
            debug_assert!(released);
        }
        result
    }

    pub(in crate::codec) fn checked_member_scan(
        &self,
        offset: usize,
        checkpoint: &dyn Fn() -> Result<(), C>,
        capture: &precision_wire_model::TypedFailureCapture,
        frame: &mut MemoryReservation<'_, 'resources, A>,
        pending_boundary_bytes: usize,
        visitor: &mut CheckedEventVisitor<'_, 'source>,
    ) -> SourceFlow<Range<usize>, A::Error, C> {
        use super::checked_source_checkpoint::SourceCheckpoint;

        if !std::ptr::eq(frame.workspace(), self.memory)
            || pending_boundary_bytes as u64 > frame.retained_bytes()
        {
            return Err(SourceError::UnreportedTypedFailure);
        }
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        // The member scan already owns the live reservation. Keep the
        // original callback and its failure on that same guard.
        let resident =
            size_of::<SourceCheckpoint<'_, C>>() + size_of::<(&SourceCheckpoint<'_, C>, u64)>();
        let bytes = self.memory.checked_bytes(
            resident as u64,
            SourceCheckpoint::<C>::callback_bytes() as u64,
        );
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let bytes = bytes
            .map_err(|source| SourceError::Admission { offset, source })?
            .saturating_sub(pending_boundary_bytes as u64);
        let admitted = frame.grow(bytes);
        match precision_wire_model::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            checkpoint => {
                if admitted.is_ok() {
                    let released = frame.shrink(bytes);
                    debug_assert!(released);
                }
                drop(admitted);
                return checkpoint
                    .map(|_| ControlFlow::Break(()))
                    .map_err(SourceError::from);
            }
        }
        admitted.map_err(|source| SourceError::Admission { offset, source })?;
        let outcome = {
            let checked = SourceCheckpoint::new(checkpoint, capture);
            scan_with_admitted_checkpoint(
                self.bytes,
                self.memory,
                SourceMode::Subvalue { offset },
                &checked,
                visitor,
                std::convert::identity,
            )
        };
        let released = frame.shrink(bytes);
        debug_assert!(released);
        outcome
    }

    /// Delivers a borrowed root and its original charged source context.
    ///
    /// Context and grants remain inside their callback scope.
    /// The caller owns the visitor environment, initial call and returned result storage through transfer.
    ///
    /// ```compile_fail,E0521
    /// use precision_project_format::SourceDocument;
    /// use precision_resource_bounds::{ResourceBounds, ScopedMemory};
    /// let bounds = ResourceBounds::default();
    /// let memory = ScopedMemory::new(&bounds);
    /// let document = SourceDocument::parse(b"null", &memory).unwrap();
    /// let mut escaped = None;
    /// document.project(&mut |context, _| {
    ///     escaped = Some(context.reserve(1, 1).unwrap());
    ///     std::ops::ControlFlow::Continue(())
    /// }).unwrap();
    /// drop(escaped);
    /// ```
    ///
    /// # Errors
    /// Original replay refusal or scoped-producer protocol violation.
    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    pub fn project(
        &self,
        visitor: &mut dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()>,
    ) -> Result<Projection, SourceError<A::Error, Infallible, C>> {
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        if let Some(checkpoint) = self.checkpoint {
            let outcome = checkpoint();
            if precision_wire_model::projection_checkpoint()
                .map_err(SourceError::from)?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            outcome.map_err(|source| SourceError::Checkpoint {
                offset: self.span.start,
                source,
            })?;
        }
        let preparation_bytes = Self::projection_preparation_bytes().map_err(SourceError::from)?;
        let preparation = self.memory.reserve(preparation_bytes);
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let preparation = preparation.map_err(|source| SourceError::Admission {
            offset: self.span.start,
            source,
        })?;
        let callback_scope = super::source_projection_callback::scope_bytes(
            super::source_projection_callback::construct,
        )
        .map_err(SourceError::from)?;
        let callback_bootstrap = super::source_projection_callback::scope_bootstrap_bytes(
            super::source_projection_callback::construct,
        )
        .map_err(SourceError::from)?;
        let scope_bytes =
            const {
                precision_wire_model::checked_workspace_size(
                    0,
                    &[
                        size_of::<precision_wire_model::TypedFailureCapture>(),
                        size_of::<
                            Result<
                                precision_resource_bounds::MemoryReservation<'_, 'resources, A>,
                                A::Error,
                            >,
                        >(),
                        size_of::<
                            Result<
                                precision_resource_bounds::MemoryReservation<'_, 'resources, A>,
                                A::Error,
                            >,
                        >(),
                        size_of::<Result<Projection, SourceError<A::Error, Infallible, C>>>(),
                        size_of::<Result<Projection, SourceError<A::Error, Infallible, C>>>(),
                        size_of::<
                            Result<
                                Projection,
                                precision_wire_model::TypedFailureBoundaryError<
                                    SourceError<A::Error, Infallible, C>,
                                >,
                            >,
                        >(),
                        size_of::<(
                            &Self,
                            &mut dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()>,
                            u64,
                            u64,
                            u64,
                        )>(),
                        size_of::<(
                            &Self,
                            &mut dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()>,
                            u64,
                            u64,
                            u64,
                        )>(),
                        size_of::<
                            for<'capture> fn(
                                &'capture precision_wire_model::TypedFailureCapture,
                                (
                                    &Self,
                                    &mut dyn FnMut(
                                        &SourceContext<'_>,
                                        SourceNode<'_>,
                                    )
                                        -> ControlFlow<()>,
                                    u64,
                                    u64,
                                    u64,
                                ),
                            ) -> Result<
                                Projection,
                                SourceError<A::Error, Infallible, C>,
                            >,
                        >(),
                        size_of::<&Self>(),
                        size_of::<
                            &mut dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()>,
                        >(),
                        size_of::<u64>(),
                        size_of::<u64>(),
                        size_of::<u64>(),
                        size_of::<&precision_wire_model::TypedFailureCapture>(),
                        size_of::<&Self>(),
                        size_of::<
                            &mut dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()>,
                        >(),
                        size_of::<u64>(),
                        size_of::<u64>(),
                        size_of::<&precision_wire_model::TypedFailureCapture>(),
                    ],
                )
            }
            .map_err(SourceError::from)?;
        macro_rules! operation_scope_bytes {
            ($checkpoint:expr) => {
                precision_wire_model::checked_workspace_size(
                    0,
                    &[
                        size_of::<
                            Option<
                                super::checked_source_checkpoint::CheckedSourceCheckpoint<
                                    '_,
                                    '_,
                                    '_,
                                    A,
                                    C,
                                >,
                            >,
                        >()
                        .saturating_sub(if $checkpoint {
                            size_of::<
                                super::checked_source_checkpoint::CheckedSourceCheckpoint<
                                    '_,
                                    '_,
                                    '_,
                                    A,
                                    C,
                                >,
                            >()
                        } else {
                            0
                        }),
                        size_of::<
                            &Option<
                                super::checked_source_checkpoint::CheckedSourceCheckpoint<
                                    '_,
                                    '_,
                                    '_,
                                    A,
                                    C,
                                >,
                            >,
                        >(),
                        size_of::<Result<Projection, SourceError<A::Error, Infallible, C>>>(),
                        size_of::<(&SourceTraversal<'_, '_, 'resources, A>, usize)>(),
                        size_of::<Option<&dyn Fn() -> ControlFlow<()>>>(),
                        size_of::<
                            Result<
                                precision_wire_model::ScratchGrant<'_>,
                                precision_wire_model::ScratchRefusal,
                            >,
                        >(),
                        size_of::<
                            Result<
                                ControlFlow<(), precision_wire_model::ScratchGrant<'_>>,
                                precision_wire_model::ProjectionError,
                            >,
                        >(),
                        size_of::<
                            Result<
                                ControlFlow<(), precision_wire_model::ScratchGrant<'_>>,
                                precision_wire_model::ProjectionError,
                            >,
                        >(),
                        size_of::<precision_wire_model::ScratchGrant<'_>>(),
                        size_of::<u64>(),
                    ],
                )
            };
        }
        let operation_scope = if self.checkpoint.is_some() {
            const { operation_scope_bytes!(true) }
        } else {
            const { operation_scope_bytes!(false) }
        }
        .map_err(SourceError::from)?;
        let scope = self.memory.reserve(scope_bytes);
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let operation_grant = scope.map_err(|source| SourceError::Admission {
            offset: self.span.start,
            source,
        })?;
        drop(preparation);
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let outcome = precision_wire_model::with_typed_failure_state(
            (
                self,
                visitor,
                callback_scope,
                callback_bootstrap,
                operation_scope,
            ),
            Self::project_scoped_state,
        )
        .map_err(|error| match error {
            precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
            precision_wire_model::TypedFailureBoundaryError::Unreported => {
                SourceError::UnreportedTypedFailure
            }
        });
        drop(operation_grant);
        let checkpoint = precision_wire_model::projection_checkpoint().map_err(SourceError::from);
        match outcome {
            Err(source) => Err(source),
            Ok(projected) => match checkpoint? {
                ControlFlow::Continue(()) => Ok(projected),
                ControlFlow::Break(()) => Ok(Projection::Stopped),
            },
        }
    }

    fn projection_preparation_bytes() -> Result<u64, precision_wire_model::ProjectionError> {
        const {
            let sized = 'sizing: {
                let mut bytes = 0_usize;
                macro_rules! add_size {
                    ($type:ty) => {
                        let Some(sum) = bytes.checked_add(size_of::<$type>()) else {
                            break 'sizing None;
                        };
                        bytes = sum;
                    };
                }
                add_size!(Result<u64, precision_wire_model::ProjectionError>);
                add_size!(Result<u64, precision_wire_model::ProjectionError>);
                add_size!(u64);
                add_size!(u64);
                add_size!(u64);
                add_size!(u64);
                add_size!(
                    Result<
                        precision_resource_bounds::MemoryReservation<'_, 'resources, A>,
                        A::Error,
                    >
                );
                add_size!(precision_resource_bounds::MemoryReservation<'_, 'resources, A>);
                if (bytes as u128) > (u64::MAX as u128) {
                    break 'sizing None;
                }
                Some(bytes as u64)
            };
            match sized {
                Some(bytes) => Ok(bytes),
                None => Err(precision_wire_model::ProjectionError::WorkspaceSizeOverflow),
            }
        }
    }

    fn project_scoped_state(
        capture: &precision_wire_model::TypedFailureCapture,
        (document, visitor, callback_scope, callback_bootstrap, operation_scope): (
            &Self,
            &mut SourceConsumer<'_>,
            u64,
            u64,
            u64,
        ),
    ) -> Result<Projection, SourceError<A::Error, Infallible, C>> {
        document.project_scoped(
            capture,
            visitor,
            callback_scope,
            callback_bootstrap,
            operation_scope,
        )
    }

    fn project_scoped(
        &self,
        capture: &precision_wire_model::TypedFailureCapture,
        visitor: &mut dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()>,
        callback_scope: u64,
        callback_bootstrap: u64,
        operation_scope: u64,
    ) -> Result<Projection, SourceError<A::Error, Infallible, C>> {
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let scope = self.memory.reserve(operation_scope);
        let operation_grant = match scope {
            Ok(scope) => scope,
            Err(source) => {
                return match capture.capture() {
                    Ok(true) => Err(SourceError::Admission {
                        offset: self.span.start,
                        source,
                    }),
                    Ok(false) => Ok(Projection::Stopped),
                    Err(prior) => Err(SourceError::from(prior)),
                };
            }
        };
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let outcome =
            self.project_scoped_inner(capture, visitor, callback_scope, callback_bootstrap);
        drop(operation_grant);
        let checkpoint = precision_wire_model::projection_checkpoint().map_err(SourceError::from);
        match outcome {
            Err(source) => Err(source),
            Ok(projected) => match checkpoint? {
                ControlFlow::Continue(()) => Ok(projected),
                ControlFlow::Break(()) => Ok(Projection::Stopped),
            },
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    fn project_scoped_inner(
        &self,
        capture: &precision_wire_model::TypedFailureCapture,
        visitor: &mut dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()>,
        callback_scope: u64,
        callback_bootstrap: u64,
    ) -> Result<Projection, SourceError<A::Error, Infallible, C>> {
        let checked = if let Some(callback) = self.checkpoint {
            match super::checked_source_checkpoint::CheckedSourceCheckpoint::new(
                callback,
                capture,
                self.memory,
                self.span.start,
            )? {
                ControlFlow::Continue(checked) => Some(checked),
                ControlFlow::Break(()) => return Ok(Projection::Stopped),
            }
        } else {
            None
        };
        let checkpoint = || {
            checked
                .as_ref()
                .map_or(ControlFlow::Continue(()), CheckedSourceCheckpoint::check)
        };
        let ControlFlow::Continue(mut traversal) = (if checked.is_some() {
            SourceTraversal::new_checked(
                self.bytes,
                self.memory,
                self.span.start,
                capture,
                &checkpoint,
            )
        } else {
            SourceTraversal::new(self.bytes, self.memory, self.span.start, Some(capture))
        })
        .map_err(SourceError::with_checkpoint_error)?
        else {
            return Ok(Projection::Stopped);
        };
        traversal.verified_document = true;
        let cursor = match SourceCursor::new(&traversal, self.span.start) {
            Ok(ControlFlow::Continue(cursor)) => cursor,
            Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            Err(source) => {
                return Err(traversal
                    .failure
                    .borrow_mut()
                    .take()
                    .unwrap_or_else(|| SourceError::from(source))
                    .with_checkpoint_error());
            }
        };
        let check_progress = {
            let traversal = &traversal;
            move |offset| traversal.checkpoint_at(offset)
        };
        let ControlFlow::Continue(account) = ChargedPass::new(
            self.memory,
            self.span.start,
            &traversal.failure,
            traversal.typed_failure,
            Some(&check_progress),
        )
        .map_err(SourceError::with_checkpoint_error)?
        else {
            return Ok(Projection::Stopped);
        };
        let ControlFlow::Continue(frame) =
            SourcePassContext::new(&account, self.memory, self.span.start)
                .map_err(SourceError::with_checkpoint_error)?
        else {
            return Ok(Projection::Stopped);
        };
        let context = &frame.context;
        let projected = 'projection: {
            let retain = super::source_projection_callback::retain_failure;
            let reserve = super::source_projection_callback::reserve;
            let preparation_support = match reserve(context, callback_bootstrap) {
                Ok(ControlFlow::Continue(grant)) => grant,
                Ok(ControlFlow::Break(())) => break 'projection Ok(Projection::Stopped),
                Err(source) => break 'projection retain(capture, Err(source)),
            };
            let (construction_bytes, resident_bytes) =
                match super::source_projection_callback::reservation_bytes(
                    super::source_projection_callback::construct,
                ) {
                    Ok(bytes) => bytes,
                    Err(source) => break 'projection retain(capture, Err(source)),
                };
            let factory_bytes = match precision_wire_model::SourceProjectionBootstrap::<
                SourceCursor<'_, '_, '_, '_, A>,
            >::factory_bytes()
            {
                Ok(bytes) => bytes,
                Err(source) => break 'projection retain(capture, Err(source)),
            };
            let preparation_frame = match reserve(context, callback_scope) {
                Ok(ControlFlow::Continue(grant)) => grant,
                Ok(ControlFlow::Break(())) => break 'projection Ok(Projection::Stopped),
                Err(source) => break 'projection retain(capture, Err(source)),
            };
            drop(preparation_support);
            match precision_wire_model::projection_checkpoint() {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => break 'projection Ok(Projection::Stopped),
                Err(source) => break 'projection retain(capture, Err(source)),
            }
            let construction = match reserve(context, construction_bytes) {
                Ok(ControlFlow::Continue(grant)) => grant,
                Ok(ControlFlow::Break(())) => break 'projection Ok(Projection::Stopped),
                Err(source) => break 'projection retain(capture, Err(source)),
            };
            let resident = match reserve(context, resident_bytes) {
                Ok(ControlFlow::Continue(grant)) => grant,
                Ok(ControlFlow::Break(())) => break 'projection Ok(Projection::Stopped),
                Err(source) => break 'projection retain(capture, Err(source)),
            };
            let factory_frame = match reserve(context, factory_bytes) {
                Ok(ControlFlow::Continue(grant)) => grant,
                Ok(ControlFlow::Break(())) => break 'projection Ok(Projection::Stopped),
                Err(source) => break 'projection retain(capture, Err(source)),
            };
            let bootstrap = match precision_wire_model::SourceProjectionBootstrap::new(context) {
                Ok(ControlFlow::Continue(bootstrap)) => bootstrap,
                Ok(ControlFlow::Break(())) => break 'projection Ok(Projection::Stopped),
                Err(source) => break 'projection retain(capture, Err(source)),
            };
            drop(factory_frame);
            match precision_wire_model::projection_checkpoint() {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => break 'projection Ok(Projection::Stopped),
                Err(source) => break 'projection retain(capture, Err(source)),
            }
            drop(preparation_frame);
            match precision_wire_model::projection_checkpoint() {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => break 'projection Ok(Projection::Stopped),
                Err(source) => break 'projection retain(capture, Err(source)),
            }
            let constructor: fn(_) -> _ = super::source_projection_callback::construct;
            let mut callback = constructor((context, visitor));
            drop(construction);
            match precision_wire_model::projection_checkpoint() {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => break 'projection Ok(Projection::Stopped),
                Err(source) => break 'projection retain(capture, Err(source)),
            }
            let projected = retain(
                capture,
                project_source_in(bootstrap, &cursor, &mut callback),
            );
            drop(callback);
            drop(resident);
            let checked = precision_wire_model::projection_checkpoint();
            match projected {
                Err(source) => break 'projection Err(source),
                Ok(projected) => match checked {
                    Ok(ControlFlow::Continue(())) => break 'projection Ok(projected),
                    Ok(ControlFlow::Break(())) => break 'projection Ok(Projection::Stopped),
                    Err(source) => break 'projection retain(capture, Err(source)),
                },
            }
        };
        if let Some(source) = checked
            .as_ref()
            .and_then(CheckedSourceCheckpoint::take_failure)
        {
            return Err(SourceError::Checkpoint {
                offset: traversal.checkpoint_offset().unwrap_or(self.span.start),
                source,
            });
        }
        if let Some(error) = traversal.failure.borrow_mut().take() {
            return Err(error.with_checkpoint_error());
        }
        projected.map_err(SourceError::from)
    }

    /// Projects a model-owned validated view without constructing its complete owned value.
    ///
    /// Custom model implementations retain responsibility for their own workspace and predicates.
    /// A governed caller owns visitor construction, the admission attempt and returned result through transfer.
    ///
    /// # Errors
    /// First original source, domain or caller failure.
    pub fn with_model<T: precision_wire_model::SourceModel, V: std::error::Error + 'static>(
        &self,
        visitor: &mut impl FnMut(&dyn precision_wire_model::WireValue) -> Result<ControlFlow<()>, V>,
    ) -> Result<Projection, crate::codec::ModelSourceError<A::Error, T::Error, V, C>> {
        let origin = ModelReplayOrigin::at(self.span.start, 0);
        if self.check_model_entry::<T, V>(origin.offset)?.is_break() {
            return Ok(Projection::Stopped);
        }
        let adapted = move |_: &SourceContext<'_>, value: &dyn precision_wire_model::WireValue| {
            visitor(value)
        };
        self.with_model_context_started::<T, V, _, _>(
            origin,
            adapted,
            model_visitor::UseSourceModel,
            None,
            0,
        )
    }

    /// Projects a validated model with its original source context available to the consumer.
    /// A governed caller owns visitor construction, the admission attempt and returned result through transfer.
    ///
    /// ```compile_fail,E0521
    /// use precision_project_format::SourceDocument;
    /// use precision_resource_bounds::{ResourceBounds, ScopedMemory};
    /// use std::{convert::Infallible, ops::ControlFlow};
    /// let bounds = ResourceBounds::default();
    /// let memory = ScopedMemory::new(&bounds);
    /// let document = SourceDocument::parse(b"true", &memory).unwrap();
    /// let mut escaped = None;
    /// document.with_model_context::<bool, Infallible>(&mut |context, _| {
    ///     escaped = Some(context.reserve(1, 1).unwrap());
    ///     Ok(ControlFlow::Continue(()))
    /// }).unwrap();
    /// drop(escaped);
    /// ```
    ///
    /// # Errors
    /// First original source, domain or caller failure.
    pub fn with_model_context<
        T: precision_wire_model::SourceModel,
        V: std::error::Error + 'static,
    >(
        &self,
        visitor: &mut impl FnMut(
            &SourceContext<'_>,
            &dyn precision_wire_model::WireValue,
        ) -> Result<ControlFlow<()>, V>,
    ) -> Result<Projection, crate::codec::ModelSourceError<A::Error, T::Error, V, C>> {
        let origin = ModelReplayOrigin::at(self.span.start, 0);
        self.with_model_context_at::<T, V>(origin, 0, visitor)
    }

    /// Constructs a model through its declared entrance and lends its admitted value.
    ///
    /// The visitor's output is tentative until traversal and its final checkpoint succeed.
    ///
    /// # Errors
    /// Original source, construction, checkpoint or visitor refusal.
    pub fn with_constructed_model<T, V>(
        &self,
        visitor: &mut impl FnMut(&T::Value) -> Result<ControlFlow<()>, V>,
    ) -> Result<Projection, crate::codec::ModelSourceError<A::Error, T::Error, V, C>>
    where
        T: precision_wire_model::SourceConstruction,
        V: std::error::Error + 'static,
    {
        let origin = ModelReplayOrigin::at(self.span.start, 0);
        if self.check_model_entry::<T, V>(origin.offset)?.is_break() {
            return Ok(Projection::Stopped);
        }
        self.with_model_context_started::<T, V, _, _>(
            origin,
            |_, _| Ok(ControlFlow::Continue(())),
            model_visitor::UseConstructed(visitor),
            None,
            0,
        )
    }

    pub(in crate::codec) fn with_member_model<
        T: precision_wire_model::SourceModel,
        V: std::error::Error + 'static,
    >(
        &self,
        position: precision_wire_model::SourcePosition,
        consumed_depth: usize,
        pending_reply: usize,
        visitor: &mut impl FnMut(
            &SourceContext<'_>,
            &dyn precision_wire_model::WireValue,
        ) -> Result<ControlFlow<()>, V>,
    ) -> Result<Projection, crate::codec::ModelSourceError<A::Error, T::Error, V, C>> {
        let origin = ModelReplayOrigin::at(position.value(), consumed_depth);
        self.with_model_context_at::<T, V>(origin, pending_reply, visitor)
    }

    pub(in crate::codec) fn with_member_model_action<
        T: precision_wire_model::SourceModel,
        V: std::error::Error + 'static,
    >(
        &self,
        position: precision_wire_model::SourcePosition,
        consumed_depth: usize,
        action: &mut precision_wire_model::LocalModelAction<'_, T::Error>,
        visitor: &mut impl FnMut(
            &SourceContext<'_>,
            &dyn precision_wire_model::WireValue,
        ) -> Result<ControlFlow<()>, V>,
    ) -> Result<Projection, crate::codec::ModelSourceError<A::Error, T::Error, V, C>> {
        let origin = ModelReplayOrigin::at(position.value(), consumed_depth);
        if precision_wire_model::check_direct_model::<T>()
            .map_err(crate::codec::ModelSourceError::from)?
            .is_break()
            || self.check_model_entry::<T, V>(origin.offset)?.is_break()
        {
            return Ok(Projection::Stopped);
        }
        self.with_model_context_started::<T, V, _, _>(
            origin,
            visitor,
            model_visitor::UseLocalAction(action),
            None,
            0,
        )
    }

    pub(in crate::codec) fn with_member_verdict<T: precision_wire_model::SourceModel>(
        &self,
        position: precision_wire_model::SourcePosition,
        consumed_depth: usize,
        claim_text_paths: Option<&super::ClaimTextPaths<'_>>,
        action: &mut impl FnMut(
            &precision_wire_model::ModelOperation<'_, '_, '_, T::Error>,
            SourceNode<'_>,
        ) -> Result<Projection, T::Error>,
        preparation: Option<(&mut MemoryReservation<'_, 'resources, A>, &mut u64)>,
    ) -> Result<Projection, ModelSourceError<A::Error, T::Error, Infallible, C>> {
        let origin = ModelReplayOrigin {
            offset: position.value(),
            consumed_depth,
            claim_text_paths,
        };
        if precision_wire_model::check_direct_model::<T>()
            .map_err(ModelSourceError::from)?
            .is_break()
            || self
                .check_model_entry::<T, Infallible>(origin.offset)?
                .is_break()
        {
            return Ok(Projection::Stopped);
        }
        self.with_model_context_started::<T, Infallible, _, _>(
            origin,
            |_, _| Ok(ControlFlow::Continue(())),
            model_visitor::UseLocalVerdict(action),
            preparation,
            0,
        )
    }

    /// Runs source semantics on an already proved member without reconstructing its source node.
    /// The caller's guard belongs to this document and already covers the typed reply.
    pub(in crate::codec) fn with_proved_member<T, Output>(
        &self,
        position: precision_wire_model::SourcePosition,
        frame: &mut precision_resource_bounds::MemoryReservation<'_, 'resources, A>,
        action_workspace: usize,
        action: impl FnOnce(&SourceContext<'_>) -> Result<ControlFlow<(), Output>, T::Error>,
    ) -> ModelFlow<Output, A::Error, T::Error, Infallible, C>
    where
        T: precision_wire_model::SourceModel,
    {
        self.with_proved_member_reporting::<T, Output, Infallible>(
            position,
            frame,
            action_workspace,
            false,
            |context| action(context).map_err(|source| ModelSourceError::Domain { source }),
        )
    }

    /// Runs an already admitted scalar or cursor using only the original source checkpoints.
    /// The caller's guard covers the typed result and belongs to the passive, inert account.
    /// The action performs any independent entry admission on that same account.
    pub(in crate::codec) fn with_inert_member_checkpoints<T, Output>(
        &self,
        position: SourcePosition,
        frame: &mut MemoryReservation<'_, 'resources, A>,
        (action_workspace, vacant_caller_reply): (usize, u64),
        action: impl FnOnce(
            &ScopedMemory<'resources, A>,
            &InertMemberCheckpoints<'_, C>,
        ) -> Result<
            ControlFlow<(), Output>,
            ModelSourceError<A::Error, T::Error, Infallible, C>,
        >,
    ) -> ModelFlow<Output, A::Error, T::Error, Infallible, C>
    where
        T: precision_wire_model::SourceModel,
    {
        use precision_wire_model::{TypedFailureBoundaryError, model_projection_checkpoint};

        debug_assert!(std::ptr::eq(frame.workspace(), self.memory));
        debug_assert!(self.memory.admission().live_memory_admission_is_passive());
        debug_assert!(self.memory.admission().local_source_checkpoint_is_inert());
        debug_assert!(self.memory.admission().shares_live_and_source_admission());
        let offset = position.value();
        if precision_wire_model::check_direct_model::<T>()
            .map_err(ModelSourceError::from)?
            .is_break()
            || self.check_model_entry::<T, Infallible>(offset)?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let bytes = self.inert_member_bytes::<T, Output>(
            action_workspace,
            vacant_caller_reply,
            size_of_val(&action),
        )?;
        let memory = self.memory;
        let caller = self.checkpoint;
        let admitted = frame.grow(bytes);
        let checkpoint = model_projection_checkpoint::<T::Error>();
        let inspect = |checkpoint: Result<ControlFlow<()>, ModelProjectionError<T::Error>>| {
            if checkpoint?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let checked = precision_wire_model::with_typed_failure_scope(|capture| {
                let reclaim = ReclaimAdmittedSource(memory);
                let checkpoints = InertMemberCheckpoints {
                    position: Cell::new(position),
                    caller: caller.map(|callback| SourceCheckpoint::new(callback, capture)),
                    capture,
                };
                let result = match action(memory, &checkpoints) {
                    Ok(ControlFlow::Continue(value)) => checkpoints
                        .check(None)
                        .map(|flow| flow.map_continue(|()| value))
                        .map_err(|source| {
                            ModelSourceError::from(ModelProjectionError::<T::Error>::from(source))
                        }),
                    outcome => outcome,
                };
                drop(reclaim);
                if let Some((offset, source)) = checkpoints.take_failure() {
                    return Err(ModelSourceError::Source {
                        source: SourceError::Checkpoint { offset, source },
                    });
                }
                match result {
                    Ok(value) => Ok(value),
                    Err(source) if capture.owns_stop() => Err(source),
                    Err(source) => match capture.capture() {
                        Ok(true) => Err(source),
                        Ok(false) => Ok(ControlFlow::Break(())),
                        Err(source) => Err(ModelSourceError::from(
                            ModelProjectionError::<T::Error>::from(source),
                        )),
                    },
                }
            });
            match checked {
                Ok(value) => Ok(value),
                Err(TypedFailureBoundaryError::Operation(source)) => Err(source),
                Err(TypedFailureBoundaryError::Unreported) => Err(ModelSourceError::Source {
                    source: SourceError::UnreportedTypedFailure,
                }),
            }
        };
        // Checkpoint precedence is independent of whether the phase was
        // funded. Only the successful grant owns storage to release.
        let result = match (admitted, checkpoint) {
            (Ok(()), checkpoint) => {
                let result = inspect(checkpoint);
                let released = frame.shrink(bytes);
                debug_assert!(released);
                result
            }
            (Err(source), Ok(ControlFlow::Continue(()))) => Err(ModelSourceError::Source {
                source: SourceError::Admission { offset, source },
            }),
            (Err(_), Ok(ControlFlow::Break(()))) => Ok(ControlFlow::Break(())),
            (Err(_), Err(source)) => Err(source.into()),
        };
        if result.is_ok() && model_projection_checkpoint::<T::Error>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        result
    }

    fn inert_member_bytes<T: precision_wire_model::SourceModel, Output>(
        &self,
        action_workspace: usize,
        vacant_caller_reply: u64,
        action_bytes: usize,
    ) -> Result<u64, ModelProjectionError<T::Error>> {
        let reply = size_of::<
            Result<ControlFlow<(), Output>, ModelSourceError<A::Error, T::Error, Infallible, C>>,
        >();
        let callback = if self.checkpoint.is_some() {
            SourceCheckpoint::<C>::callback_bytes()
        } else {
            0
        };
        let projection_reply = size_of::<Result<ControlFlow<()>, ProjectionError>>();
        let check_reply = projection_reply + size_of::<SourceCheckpointStatus>();
        let checking = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<(&InertMemberCheckpoints<'_, C>, Option<SourcePosition>)>(),
                callback.max(check_reply),
            ],
        )
        .map_err(ModelProjectionError::<T::Error>::from)?;
        // The cursor's checkpoint already owns its receiving projection
        // reply. The final checkpoint coexists with the live action value.
        let cursor = precision_wire_model::checked_workspace_size(
            checking - projection_reply as u64,
            &[action_workspace.max(projection_reply)],
        )
        .map_err(ModelProjectionError::<T::Error>::from)?;
        let finishing =
            precision_wire_model::checked_workspace_size(checking, &[size_of::<Output>()])
                .map_err(ModelProjectionError::<T::Error>::from)?;
        // The enclosing validator's reply stays vacant until this scope has
        // consumed its own verdict. Its unused capacity covers the action's
        // working stage, including the argument that carries the loan.
        let caller_workspace = vacant_caller_reply.saturating_sub(size_of::<u64>() as u64);
        let phase = cursor
            .max(finishing)
            .saturating_sub(reply as u64)
            .saturating_sub(caller_workspace);
        precision_wire_model::checked_workspace_size(
            phase,
            &[
                size_of::<precision_wire_model::TypedFailureCapture>(),
                size_of::<InertMemberCheckpoints<'_, C>>(),
                size_of::<ReclaimAdmittedSource<'_, '_, A>>(),
                size_of::<(
                    &ScopedMemory<'resources, A>,
                    &mut MemoryReservation<'_, '_, A>,
                    u64,
                )>(),
                action_bytes,
            ],
        )
        .map_err(ModelProjectionError::<T::Error>::from)
    }

    /// Runs an action on a proved member while retaining its typed consumer failure.
    /// The caller admits the receiving result in the original document's guard.
    pub(in crate::codec) fn with_proved_member_reporting<T, Output, Visitor>(
        &self,
        position: precision_wire_model::SourcePosition,
        frame: &mut precision_resource_bounds::MemoryReservation<'_, 'resources, A>,
        action_workspace: usize,
        replay_token: bool,
        action: impl FnOnce(
            &SourceContext<'_>,
        ) -> Result<
            ControlFlow<(), Output>,
            ModelSourceError<A::Error, T::Error, Visitor, C>,
        >,
    ) -> ModelFlow<Output, A::Error, T::Error, Visitor, C>
    where
        T: precision_wire_model::SourceModel,
        Visitor: std::error::Error + 'static,
    {
        self.with_proved_member_access::<T, Output, Visitor, precision_wire_model::ProjectionError, false>(
            position, frame, action_workspace, replay_token, move |context, _| action(context),
        )
    }

    /// Lends proved scalar replay under the same checked member and failure account.
    /// The caller admits the receiving result in the original document's guard.
    #[expect(clippy::expect_used, reason = "the access was asked for a text replay")]
    pub(in crate::codec) fn with_proved_member_text<T, Output, LeafFailure>(
        &self,
        position: precision_wire_model::SourcePosition,
        frame: &mut precision_resource_bounds::MemoryReservation<'_, 'resources, A>,
        action_workspace: usize,
        action: impl FnOnce(
            &SourceContext<'_>,
            &ProvedTextReplay<'_, LeafFailure>,
        ) -> Result<ControlFlow<(), Output>, T::Error>,
    ) -> ModelFlow<Output, A::Error, T::Error, Infallible, C>
    where
        T: precision_wire_model::SourceModel,
        LeafFailure: std::error::Error + From<precision_wire_model::ProjectionError> + 'static,
    {
        self.with_proved_member_access::<T, Output, Infallible, LeafFailure, true>(
            position,
            frame,
            action_workspace,
            true,
            move |context, replay| {
                action(context, replay.expect("proved text replay"))
                    .map_err(|source| ModelSourceError::Domain { source })
            },
        )
    }

    /// Replays a proved string on its original producer, with a typed consumer failure.
    #[expect(clippy::expect_used, reason = "the access was asked for a text replay")]
    pub(in crate::codec) fn with_proved_member_text_reporting<T, Output, Visitor>(
        &self,
        position: precision_wire_model::SourcePosition,
        frame: &mut MemoryReservation<'_, 'resources, A>,
        action: impl FnOnce(
            &SourceContext<'_>,
            &ProvedTextReplay<'_, precision_wire_model::ProjectionError>,
        ) -> Result<
            ControlFlow<(), Output>,
            ModelSourceError<A::Error, T::Error, Visitor, C>,
        >,
    ) -> ModelFlow<Output, A::Error, T::Error, Visitor, C>
    where
        T: precision_wire_model::SourceModel,
        Visitor: std::error::Error + 'static,
    {
        self.with_proved_member_access::<T, Output, Visitor, precision_wire_model::ProjectionError, true>(
            position, frame, 0, false, move |context, replay| {
                action(context, replay.expect("proved text replay"))
            },
        )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    fn with_proved_member_access<T, Output, Visitor, LeafFailure, const TEXT: bool>(
        &self,
        position: precision_wire_model::SourcePosition,
        frame: &mut precision_resource_bounds::MemoryReservation<'_, 'resources, A>,
        action_workspace: usize,
        replay_token: bool,
        action: impl FnOnce(
            &SourceContext<'_>,
            Option<&ProvedTextReplay<'_, LeafFailure>>,
        ) -> Result<
            ControlFlow<(), Output>,
            ModelSourceError<A::Error, T::Error, Visitor, C>,
        >,
    ) -> ModelFlow<Output, A::Error, T::Error, Visitor, C>
    where
        T: precision_wire_model::SourceModel,
        Visitor: std::error::Error + 'static,
        LeafFailure: std::error::Error + From<precision_wire_model::ProjectionError> + 'static,
    {
        use super::checked_source_checkpoint::{SourceCheckpoint, SourceCheckpointStatus};
        use precision_wire_model::{
            ModelProjectionError, TypedFailureBoundaryError, TypedFailureCapture,
        };

        let offset = position.value();
        if precision_wire_model::check_direct_model::<T>()
            .map_err(ModelSourceError::from)?
            .is_break()
            || self.check_model_entry::<T, Visitor>(offset)?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let callback_bytes = if self.checkpoint.is_some() {
            SourceCheckpoint::<C>::callback_bytes()
        } else {
            0
        };
        let reply = size_of::<
            Result<ControlFlow<(), Output>, ModelSourceError<A::Error, T::Error, Visitor, C>>,
        >();
        // Before the action produces its reply, the same guard can admit its live cursor.
        let action_extra = action_workspace.saturating_sub(reply);
        let shared = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<TypedFailureCapture>(),
                size_of::<Option<SourceCheckpoint<'_, C>>>(),
                callback_bytes,
                size_of::<(&Self, usize, &mut u64)>(),
                size_of::<u64>(),
                size_of_val(&action),
            ],
        )
        .map_err(ModelProjectionError::<T::Error>::from)?;
        let action_bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                action_extra,
                size_of::<SourceContext<'_>>(),
                size_of::<ChargedPass<'_, '_, '_, A, ()>>(),
                size_of::<RefCell<Option<SourceError<A::Error, Infallible>>>>(),
                size_of::<Cell<usize>>(),
                size_of::<&Cell<usize>>(),
                if TEXT {
                    size_of::<ProvedTextSource<'_, '_, '_, 'resources, A, C>>()
                        + size_of::<Option<&ProvedTextReplay<'_, LeafFailure>>>()
                } else {
                    0
                },
            ],
        )
        .map_err(ModelProjectionError::<T::Error>::from)?;
        let complete = shared
            .checked_add(action_bytes)
            .ok_or(ModelProjectionError::<T::Error>::WorkspaceSizeOverflow)?;
        // The exact token is replayed with its original source authority.
        // The action account begins after that token and its parser retire.
        let initial = if replay_token { shared } else { complete };
        let admitted = frame.grow(initial);
        let mut active = if admitted.is_ok() { initial } else { 0 };
        let result = (|| {
            if precision_wire_model::model_projection_checkpoint::<T::Error>()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            admitted.map_err(|source| ModelSourceError::Source {
                source: SourceError::Admission { offset, source },
            })?;
            let checked = precision_wire_model::with_typed_failure_scope(|capture| {
                let checked = self
                    .checkpoint
                    .map(|callback| SourceCheckpoint::new(callback, capture));
                if replay_token
                    && self
                        .recheck_proved_member_token(offset, capture, checked.as_ref(), reply)
                        .map_err(|source| ModelSourceError::Source { source })?
                        .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                if replay_token {
                    let admitted = frame.grow(action_bytes);
                    if admitted.is_ok() {
                        active = complete;
                    }
                    if precision_wire_model::model_projection_checkpoint::<T::Error>()?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    admitted.map_err(|source| ModelSourceError::Source {
                        source: SourceError::Admission { offset, source },
                    })?;
                }
                let checkpoint_offset = Cell::new(offset);
                let check = |offset| match checked.as_ref().map(SourceCheckpoint::check_status) {
                    Some(SourceCheckpointStatus::Selected) => {
                        checkpoint_offset.set(offset);
                        ControlFlow::Break(())
                    }
                    Some(SourceCheckpointStatus::Stopped) => ControlFlow::Break(()),
                    Some(SourceCheckpointStatus::Continue) | None => ControlFlow::Continue(()),
                };
                let failure = RefCell::new(None);
                let account =
                    ChargedPass::in_admitted_scope(self.memory, offset, &failure, capture, &check);
                let context = SourceContext::charged(&account);
                let projected = if TEXT {
                    let source = ProvedTextSource {
                        document: self,
                        account: &account,
                        context: &context,
                        checkpoint: checked.as_ref(),
                        checkpoint_offset: &checkpoint_offset,
                    };
                    let replay_text = move |position, observed: Option<&super::ObservedCheckedString<'_>>,
                                       character_workspace, visit: &mut ProvedTextVisitor<'_, LeafFailure>| {
                        Self::visit_proved_text(position, &source, observed, character_workspace, visit)
                    };
                    action(&context, Some(&replay_text))
                } else {
                    action(&context, None)
                };
                let result = match projected {
                    Ok(ControlFlow::Continue(value)) => (if replay_token {
                        precision_wire_model::projection_checkpoint()
                    } else {
                        context.checkpoint_at(position)
                    })
                    .map(|flow| flow.map_continue(|()| value))
                    .map_err(|source| {
                        ModelSourceError::from(ModelProjectionError::<T::Error>::from(source))
                    }),
                    Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
                    Err(source) => Err(source),
                };
                drop(account);
                if let Some(source) = checked.as_ref().and_then(SourceCheckpoint::take_failure) {
                    return Err(ModelSourceError::Source {
                        source: SourceError::Checkpoint {
                            offset: checkpoint_offset.get(),
                            source,
                        },
                    });
                }
                if let Some(source) = failure.into_inner() {
                    return Err(ModelSourceError::Source {
                        source: source.with_checkpoint_error(),
                    });
                }
                match result {
                    Ok(value) => Ok(value),
                    Err(source) => match capture.capture() {
                        Ok(true) => Err(source),
                        Ok(false) => Ok(ControlFlow::Break(())),
                        Err(source) => Err(ModelSourceError::from(
                            ModelProjectionError::<T::Error>::from(source),
                        )),
                    },
                }
            });
            match checked {
                Ok(value) => Ok(value),
                Err(TypedFailureBoundaryError::Operation(source)) => Err(source),
                Err(TypedFailureBoundaryError::Unreported) => Err(ModelSourceError::Source {
                    source: SourceError::UnreportedTypedFailure,
                }),
            }
        })();
        if active != 0 {
            let released = frame.shrink(active);
            debug_assert!(released);
        }
        if result.is_ok()
            && precision_wire_model::model_projection_checkpoint::<T::Error>()?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        result
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    fn visit_proved_text<
        Failure: std::error::Error + From<precision_wire_model::ProjectionError> + 'static,
    >(
        position: precision_wire_model::SourcePosition,
        source: &ProvedTextSource<'_, '_, '_, 'resources, A, C>,
        observed: Option<&super::ObservedCheckedString<'_>>,
        character_workspace: u64,
        visit: &mut ProvedTextVisitor<'_, Failure>,
    ) -> Result<ControlFlow<()>, Failure> {
        use super::checked_source_checkpoint::SourceCheckpointStatus;
        use super::replay_string::ReplayString;
        use super::replay_token::{
            ReplayToken, checked_string_replay_bytes, replay_checked_string_at, replay_token_at,
        };
        use precision_wire_model::{ProjectionError, ScratchRefusal, WireText};

        if let Some(original) = observed
            && source.checkpoint.is_some()
        {
            return Self::visit_observed_proved_text(
                position,
                source,
                original,
                character_workspace,
                visit,
            );
        }
        let offset = position.value();
        let lexing = if source.checkpoint.is_some() {
            (checked_string_replay_bytes::<A::Error>()
                + size_of::<&super::checked_source_checkpoint::SourceCheckpoint<'_, C>>())
            .max(size_of::<
                Result<
                    Option<ReplayString<'_>>,
                    SourceError<A::Error, Infallible, CheckedCheckpointStop>,
                >,
            >())
        } else {
            size_of::<justjson::parser::Tokenizer<'_, false>>()
                + size_of::<
                    Result<
                        Option<(Range<usize>, ReplayToken<'_>)>,
                        SourceError<A::Error, Infallible, CheckedCheckpointStop>,
                    >,
                >()
                + size_of::<ReplayString<'_>>()
        };
        let decoding = size_of::<super::SourceText<'_>>()
            .max(
                size_of::<super::checked_source_text::CheckedSourceText<'_, '_>>()
                    + size_of::<(
                        &Cell<usize>,
                        usize,
                        Option<&super::checked_source_checkpoint::SourceCheckpoint<'_, C>>,
                    )>(),
            )
            .max(size_of::<ReplayString<'_>>());
        // The callback consumes its text argument before it returns a reply.
        // The underlying decoder stays borrowed through typed failure selection.
        let reply = size_of::<WireText<'_>>().max(size_of::<Result<ControlFlow<()>, Failure>>());
        let decoding = decoding + reply;
        let original_checkpoint = size_of::<Result<ControlFlow<()>, ProjectionError>>();
        let retained_token = size_of::<ReplayString<'_>>()
            + size_of::<Option<&super::checked_source_checkpoint::SourceCheckpoint<'_, C>>>();
        let returning = size_of::<Result<ControlFlow<()>, Failure>>();
        let token_handoff = (retained_token + original_checkpoint).max(returning);
        let lexical_phase = if source.checkpoint.is_some() {
            lexing.max(token_handoff)
        } else {
            lexing.max(decoding)
        };
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                lexical_phase,
                size_of::<Option<MemoryReservation<'_, 'resources, A>>>(),
                size_of::<&ProvedTextSource<'_, '_, '_, 'resources, A, C>>(),
                size_of::<(&mut ProvedTextVisitor<'_, Failure>, u64, usize)>(),
            ],
        )?;
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut residency = source.account.reserve_local(bytes);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let Some(frame) = residency.as_mut() else {
            return Err(ProjectionError::Scratch(ScratchRefusal).into());
        };
        let replayed = if let Some(checkpoint) = source.checkpoint {
            replay_checked_string_at(source.document.bytes, offset, &|| checkpoint.check())
                .map(|text| text.map(ReplayString::Checked))
        } else {
            replay_token_at(source.document.bytes, offset, None).map(|replayed| match replayed {
                Some((span, ReplayToken::Original(justjson::parser::Token::String(text))))
                    if span.start == offset =>
                {
                    Some(ReplayString::Original(text))
                }
                _ => None,
            })
        };
        let text = match replayed {
            Ok(Some(text)) => text,
            Ok(None) => {
                source
                    .account
                    .retain_proved_failure(|| ProjectionError::UnreportedTypedFailure.into());
                return Ok(ControlFlow::Break(()));
            }
            Err(failure) => {
                match failure.separate_checkpoint() {
                    Ok(failure) => source.account.retain_proved_failure(|| failure),
                    Err((location, _)) => source.checkpoint_offset.set(location),
                }
                return Ok(ControlFlow::Break(()));
            }
        };
        // The checked token stays admitted through the original position
        // checkpoint. Its decoder belongs to the later character admission.
        let handoff = match &text {
            ReplayString::Checked(_) => token_handoff,
            ReplayString::Original(_) => decoding,
        };
        let retired = frame.shrink((lexical_phase - handoff) as u64);
        debug_assert!(retired);
        if source.context.checkpoint_at(position)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if matches!(&text, ReplayString::Checked(_)) {
            // The initial check returns while the token is live. The final
            // check runs after the token and character grant have ended.
            let active = retained_token.max(original_checkpoint).max(returning);
            let released = frame.shrink((token_handoff - active) as u64);
            debug_assert!(released);
        }
        let delivered = match text {
            ReplayString::Checked(text) => {
                let extra_decoder =
                    size_of::<super::checked_source_text::CheckedSourceText<'_, '_>>()
                        - size_of::<justjson::CheckedString<'_>>()
                        + size_of::<WireText<'_>>();
                Self::deliver_proved_characters(
                    source.account,
                    character_workspace,
                    extra_decoder,
                    0,
                    move || {
                        let check_value =
                            move || match source.checkpoint.map(SourceCheckpoint::check_status) {
                                Some(SourceCheckpointStatus::Selected) => {
                                    source.checkpoint_offset.set(offset);
                                    ControlFlow::Break(())
                                }
                                Some(SourceCheckpointStatus::Stopped) => ControlFlow::Break(()),
                                Some(SourceCheckpointStatus::Continue) | None => {
                                    ControlFlow::Continue(())
                                }
                            };
                        let text = super::checked_source_text::CheckedSourceText {
                            text,
                            checkpoint: &check_value,
                        };
                        visit(WireText::Characters(&text))
                    },
                )
            }
            ReplayString::Original(text) => {
                let text = super::SourceText::from_token(text);
                match text.wire_text() {
                    WireText::Utf8(text) => visit(WireText::Utf8(text)),
                    WireText::Characters(text) => Self::deliver_proved_characters(
                        source.account,
                        character_workspace,
                        0,
                        0,
                        move || visit(WireText::Characters(text)),
                    ),
                }
            }
        };
        let result = match delivered? {
            ControlFlow::Continue(()) => source
                .context
                .checkpoint_at(position)
                .map_err(Failure::from),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }?;
        drop(residency);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(result)
    }

    fn visit_observed_proved_text<
        Failure: std::error::Error + From<precision_wire_model::ProjectionError> + 'static,
    >(
        position: precision_wire_model::SourcePosition,
        source: &ProvedTextSource<'_, '_, '_, 'resources, A, C>,
        original: &super::ObservedCheckedString<'_>,
        character_workspace: u64,
        visit: &mut ProvedTextVisitor<'_, Failure>,
    ) -> Result<ControlFlow<()>, Failure> {
        use super::checked_source_checkpoint::SourceCheckpointStatus;
        use super::checked_source_text::BorrowedCheckedSourceText;
        use precision_wire_model::{ProjectionError, ScratchRefusal, WireText};

        let offset = position.value();
        let check = |offset| match source.checkpoint.map(SourceCheckpoint::check_status) {
            Some(SourceCheckpointStatus::Selected) => {
                source.checkpoint_offset.set(offset);
                ControlFlow::Break(())
            }
            Some(SourceCheckpointStatus::Stopped) => ControlFlow::Break(()),
            Some(SourceCheckpointStatus::Continue) | None => ControlFlow::Continue(()),
        };
        let lexical = super::ObservedCheckedString::lexical_workspace_bytes(size_of_val(&check));
        let position_reply = size_of::<Result<ControlFlow<()>, ProjectionError>>();
        let retaining = position_reply.max(size_of::<Result<ControlFlow<()>, Failure>>());
        let checking = lexical.max(retaining);
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                checking,
                size_of_val(&check),
                size_of::<&super::ObservedCheckedString<'_>>(),
                size_of::<(&mut ProvedTextVisitor<'_, Failure>, u64, usize)>(),
                size_of::<Option<MemoryReservation<'_, 'resources, A>>>(),
            ],
        )?;
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut residency = source.account.reserve_local(bytes);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let Some(frame) = residency.as_mut() else {
            return Err(ProjectionError::Scratch(ScratchRefusal).into());
        };
        if !original.covers(source.document.bytes, offset) {
            source
                .account
                .retain_proved_failure(|| ProjectionError::UnreportedTypedFailure.into());
            return Ok(ControlFlow::Break(()));
        }
        match original.recheck_lexical(offset, &check) {
            Some(ControlFlow::Continue(())) => {}
            Some(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            None => {
                source
                    .account
                    .retain_proved_failure(|| ProjectionError::UnreportedTypedFailure.into());
                return Ok(ControlFlow::Break(()));
            }
        }
        // Only the original borrowed token and checkpoint receiver survive.
        // Character delivery admits the decoder and its typed reply.
        let released = frame.shrink((checking - retaining) as u64);
        debug_assert!(released);
        if source.context.checkpoint_at(position)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let decoder =
            size_of::<BorrowedCheckedSourceText<'_, '_, '_>>() + size_of::<WireText<'_>>();
        // Position checking has returned. The original source grant still
        // admits the empty reply until the character delivery writes it.
        let result = Self::deliver_proved_characters(
            source.account,
            character_workspace,
            decoder,
            retaining as u64,
            || {
                let check_value = || check(offset);
                let text = BorrowedCheckedSourceText {
                    text: original.text_ref(),
                    checkpoint: &check_value,
                };
                visit(WireText::Characters(&text))
            },
        )?;
        let outcome = if result.is_continue() {
            source.context.checkpoint_at(position)?
        } else {
            result
        };
        drop(residency);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(outcome)
    }

    fn deliver_proved_characters<
        Failure: std::error::Error + From<precision_wire_model::ProjectionError> + 'static,
    >(
        account: &ChargedPass<'_, '_, 'resources, A, ()>,
        workspace: u64,
        decoder: usize,
        pending_reply: u64,
        deliver: impl FnOnce() -> Result<ControlFlow<()>, Failure>,
    ) -> Result<ControlFlow<()>, Failure> {
        use precision_wire_model::{
            ProjectionError, ScratchRefusal, TypedFailureBoundaryError, TypedFailureCapture,
        };
        let selection = size_of::<Result<ControlFlow<()>, Failure>>()
            + size_of::<Result<bool, ProjectionError>>();
        let transfer = size_of::<Result<ControlFlow<()>, TypedFailureBoundaryError<Failure>>>();
        // The original lexical reservation owns the borrowed token and the
        // callback state. The decoder ends before its typed failure is chosen.
        let decoding = precision_wire_model::checked_workspace_size(workspace, &[decoder])?;
        let phase = decoding
            .max(selection.max(transfer) as u64)
            .saturating_sub(pending_reply);
        let bytes = precision_wire_model::checked_workspace_size(
            phase,
            &[
                size_of::<Option<MemoryReservation<'_, 'resources, A>>>(),
                size_of::<TypedFailureCapture>(),
                size_of::<&ChargedPass<'_, '_, 'resources, A, ()>>(),
            ],
        )?;
        precision_wire_model::with_typed_failure_scope(|capture| {
            // The original lexer and position checkpoint have already run.
            // Keep their account and the decoder's result destination.
            let frame = account.reserve_local(bytes);
            if precision_wire_model::projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if frame.is_none() {
                return Err(ProjectionError::Scratch(ScratchRefusal).into());
            }
            match deliver() {
                Ok(flow) => Ok(flow),
                Err(source) if capture.capture()? => Err(source),
                Err(_) => Ok(ControlFlow::Break(())),
            }
        })
        .map_err(|error| match error {
            TypedFailureBoundaryError::Operation(source) => source,
            TypedFailureBoundaryError::Unreported => ProjectionError::UnreportedTypedFailure.into(),
        })
    }

    fn recheck_proved_member_token(
        &self,
        offset: usize,
        capture: &precision_wire_model::TypedFailureCapture,
        checkpoint: Option<&super::checked_source_checkpoint::SourceCheckpoint<'_, C>>,
        admitted_reply: usize,
    ) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible, C>> {
        let poll = || checkpoint.map_or(ControlFlow::Continue(()), SourceCheckpoint::check);
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<&Self>(),
                size_of_val(&poll),
                size_of::<(&precision_wire_model::TypedFailureCapture, usize)>(),
                // The token check returns before the action starts. A lexical
                // failure moves into the same typed reply the caller already holds.
                size_of::<Result<ControlFlow<()>, SourceError<A::Error, Infallible, C>>>()
                    .saturating_sub(admitted_reply),
                size_of::<precision_resource_bounds::MemoryReservation<'_, 'resources, A>>(),
            ],
        )
        .map_err(SourceError::from)?;
        let frame = self.memory.reserve(bytes);
        if precision_wire_model::projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame.map_err(|source| SourceError::Admission { offset, source })?;
        let traversal = if checkpoint.is_some() {
            SourceTraversal::new_checked(self.bytes, self.memory, offset, capture, &poll)
        } else {
            SourceTraversal::new(self.bytes, self.memory, offset, Some(capture))
        };
        let ControlFlow::Continue(traversal) =
            traversal.map_err(SourceError::with_checkpoint_error)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let flow = (|| {
            let Some((span, _)) = traversal.read_token(offset)? else {
                return traversal.refuse(precision_wire_model::ProjectionError::ZeroRoot.into());
            };
            traversal.checkpoint_at(span.start)
        })();
        if let Some(source) = checkpoint.and_then(SourceCheckpoint::take_failure) {
            return Err(SourceError::Checkpoint {
                offset: traversal.checkpoint_offset().unwrap_or(offset),
                source,
            });
        }
        if let Some(source) = traversal.failure.borrow_mut().take() {
            return Err(source.with_checkpoint_error());
        }
        Ok(flow)
    }

    fn with_model_context_at<
        T: precision_wire_model::SourceModel,
        V: std::error::Error + 'static,
    >(
        &self,
        origin: ModelReplayOrigin<'_>,
        pending_reply: usize,
        visitor: &mut impl FnMut(
            &SourceContext<'_>,
            &dyn precision_wire_model::WireValue,
        ) -> Result<ControlFlow<()>, V>,
    ) -> Result<Projection, crate::codec::ModelSourceError<A::Error, T::Error, V, C>> {
        if self.check_model_entry::<T, V>(origin.offset)?.is_break() {
            return Ok(Projection::Stopped);
        }
        self.with_model_context_started::<T, V, _, _>(
            origin,
            visitor,
            model_visitor::UseSourceModel,
            None,
            pending_reply,
        )
    }

    pub(in crate::codec) fn check_model_entry<
        T: precision_wire_model::SourceModel,
        V: std::error::Error + 'static,
    >(
        &self,
        offset: usize,
    ) -> ModelFlow<(), A::Error, T::Error, V, C> {
        use crate::codec::ModelSourceError;
        if precision_wire_model::model_projection_checkpoint::<T::Error>()
            .map_err(ModelSourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if let Some(checkpoint) = self.checkpoint {
            let outcome = checkpoint();
            match precision_wire_model::model_projection_checkpoint::<Infallible>() {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(source) => {
                    drop(outcome);
                    return Err(ModelSourceError::from(
                        source.map_domain(|never| match never {}),
                    ));
                }
            }
            outcome.map_err(|source| ModelSourceError::Source {
                source: SourceError::Checkpoint { offset, source },
            })?;
        }
        Ok(ControlFlow::Continue(()))
    }

    fn with_model_context_started<
        T: precision_wire_model::SourceModel,
        V: std::error::Error + 'static,
        Visitor: FnMut(
            &SourceContext<'_>,
            &dyn precision_wire_model::WireValue,
        ) -> Result<ControlFlow<()>, V>,
        Direct: model_visitor::DirectReplay<T, V>,
    >(
        &self,
        origin: ModelReplayOrigin<'_>,
        visitor: Visitor,
        direct: Direct,
        preparation: Option<(&mut MemoryReservation<'_, 'resources, A>, &mut u64)>,
        pending_reply: usize,
    ) -> Result<Projection, crate::codec::ModelSourceError<A::Error, T::Error, V, C>> {
        if precision_wire_model::model_projection_checkpoint::<T::Error>()
            .map_err(ModelSourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let bytes =
            Self::model_replay_bytes::<T, V, Visitor, Direct>(pending_reply).map_err(|source| {
                ModelSourceError::from(
                    precision_wire_model::ModelProjectionError::<T::Error>::from(source),
                )
            })?;
        let capture_owner = self.memory.reserve(bytes);
        let opened = precision_wire_model::model_projection_checkpoint::<Infallible>();
        if !matches!(&opened, Ok(ControlFlow::Continue(()))) {
            drop(direct);
            drop(visitor);
            drop(capture_owner);
            return opened.map(|_| Projection::Stopped).map_err(|source| {
                ModelSourceError::from(source.map_domain(|never| match never {}))
            });
        }
        let mut capture_owner = capture_owner.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission {
                offset: origin.offset,
                source,
            },
        })?;
        if pending_reply != 0 {
            let retired = capture_owner.shrink(size_of::<usize>() as u64);
            debug_assert!(retired);
        }
        // The original admission and its projection verdict have been consumed.
        // Retire their temporary workspace while keeping the action funded.
        if let Some((reservation, temporary)) = preparation {
            let retired = reservation.shrink(std::mem::take(temporary));
            debug_assert!(retired);
        }
        // The owned captures end before their original reservation.
        let mut visitor = visitor;
        let mut direct = direct;
        let mut failure = None;
        let outcome = {
            let mut state = (self, origin, &mut visitor, &mut direct, &mut failure);
            precision_wire_model::with_typed_failure_state(
                &mut state,
                Self::invoke_model_prepared::<T, V, Visitor, Direct>,
            )
        };
        let projected = match outcome {
            Ok(projected) => projected,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(_)) => {
                return Err(failure.unwrap_or_else(|| ModelSourceError::Source {
                    source: SourceError::UnreportedTypedFailure,
                }));
            }
            Err(precision_wire_model::TypedFailureBoundaryError::Unreported) => {
                drop(failure);
                return Err(ModelSourceError::Source {
                    source: SourceError::UnreportedTypedFailure,
                });
            }
        };
        drop(failure);
        let captures = (size_of::<Visitor>()
            + size_of::<Direct>()
            + size_of::<precision_resource_bounds::MemoryReservation<'_, 'resources, A>>())
            as u64;
        let released = capture_owner.shrink(capture_owner.retained_bytes() - captures);
        debug_assert!(released);
        drop(direct);
        drop(visitor);
        drop(capture_owner);
        if precision_wire_model::model_projection_checkpoint::<T::Error>()
            .map_err(ModelSourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        Ok(projected)
    }

    fn model_replay_bytes<
        T: precision_wire_model::SourceModel,
        V: std::error::Error + 'static,
        Visitor: FnMut(
            &SourceContext<'_>,
            &dyn precision_wire_model::WireValue,
        ) -> Result<ControlFlow<()>, V>,
        Direct: model_visitor::DirectReplay<T, V>,
    >(
        pending_reply: usize,
    ) -> Result<u64, ProjectionError> {
        let replay_bytes = const {
            precision_wire_model::checked_workspace_size(
                0,
                &[
                    size_of::<precision_wire_model::TypedFailureCapture>(),
                    size_of::<ModelReplayState<'_, Self, Visitor, Direct, A::Error, T::Error, V, C>>(
                    ),
                    size_of::<
                        &mut ModelReplayState<'_, Self, Visitor, Direct, A::Error, T::Error, V, C>,
                    >(),
                    size_of::<
                        fn(
                            &precision_wire_model::TypedFailureCapture,
                            &mut ModelReplayState<
                                '_,
                                Self,
                                Visitor,
                                Direct,
                                A::Error,
                                T::Error,
                                V,
                                C,
                            >,
                        ) -> ReportedModelResult,
                    >(),
                    size_of::<
                        Result<
                            Projection,
                            precision_wire_model::TypedFailureBoundaryError<
                                model_visitor::ReportedModelFailure,
                            >,
                        >,
                    >(),
                    size_of::<ReportedModelResult>(),
                ],
            )
        };
        replay_bytes.and_then(|replay_bytes| {
            // The failure slot moves into the final reply after replay ends.
            // A checked caller can fund either use with its vacant result.
            let replay = precision_wire_model::checked_workspace_size(
                replay_bytes,
                &[
                    size_of::<Option<ModelSourceError<A::Error, T::Error, V, C>>>()
                        .saturating_sub(pending_reply),
                ],
            )?;
            let transfer =
                size_of::<Result<Projection, ModelSourceError<A::Error, T::Error, V, C>>>()
                    .saturating_sub(pending_reply);
            precision_wire_model::checked_workspace_size(
                replay.max(transfer as u64),
                &[
                    size_of::<Visitor>(),
                    size_of::<Direct>(),
                    size_of::<precision_resource_bounds::MemoryReservation<'_, 'resources, A>>(),
                    if pending_reply == 0 {
                        0
                    } else {
                        size_of::<usize>()
                    },
                ],
            )
        })
    }

    fn invoke_model_prepared<T, V, Visitor, Direct>(
        capture: &precision_wire_model::TypedFailureCapture,
        (document, origin, visitor, direct, failure): &mut ModelReplayState<
            '_,
            Self,
            Visitor,
            Direct,
            A::Error,
            T::Error,
            V,
            C,
        >,
    ) -> ReportedModelResult
    where
        T: precision_wire_model::SourceModel,
        V: std::error::Error + 'static,
        Visitor: FnMut(
            &SourceContext<'_>,
            &dyn precision_wire_model::WireValue,
        ) -> Result<ControlFlow<()>, V>,
        Direct: model_visitor::DirectReplay<T, V>,
    {
        document.with_model_context_prepared::<T, V, Visitor, Direct>(
            origin, capture, visitor, direct, failure,
        )
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    fn with_model_context_prepared<
        T: precision_wire_model::SourceModel,
        V: std::error::Error + 'static,
        Visitor: FnMut(
            &SourceContext<'_>,
            &dyn precision_wire_model::WireValue,
        ) -> Result<ControlFlow<()>, V>,
        Direct: model_visitor::DirectReplay<T, V>,
    >(
        &self,
        origin: &ModelReplayOrigin<'_>,
        outer_capture: &precision_wire_model::TypedFailureCapture,
        visitor: &mut Visitor,
        direct: &mut Direct,
        failure: &mut Option<ModelSourceError<A::Error, T::Error, V, C>>,
    ) -> ReportedModelResult {
        macro_rules! sized {
            ($outcome:expr) => {
                match $outcome {
                    Ok(bytes) => bytes,
                    Err(source) => {
                        return model_visitor::report_new(
                            outer_capture,
                            failure,
                            ModelSourceError::from(precision_wire_model::ModelProjectionError::<
                                T::Error,
                            >::from(source)),
                        )
                    }
                }
            };
        }
        let preparing = (size_of::<Result<u64, precision_wire_model::ProjectionError>>()
            + size_of::<u64>()) as u64;
        let support = {
            type ProjectionCheck = Result<ControlFlow<()>, ModelProjectionError<Infallible>>;
            let selection = size_of::<(
                &precision_wire_model::TypedFailureCapture,
                &mut Option<ModelSourceError<A::Error, T::Error, V, C>>,
                usize,
            )>();
            let slot = size_of::<
                Option<precision_resource_bounds::MemoryReservation<'_, 'resources, A>>,
            >();
            let grant =
                size_of::<precision_resource_bounds::MemoryReservation<'_, 'resources, A>>();
            let initial = size_of::<u64>() + selection + slot;
            let check = slot + size_of::<ProjectionCheck>();
            let extend = grant + size_of::<u64>() + selection + size_of::<Option<()>>();
            // The first receipt becomes the guard used by measurement and growth.
            // The initial receiver is gone before the layout or extension is used.
            let bytes = (initial.max(check).max(extend) as u64).max(preparing + grant as u64);
            let mut selection = (outer_capture, &mut *failure, origin.offset);
            self.memory.reserve_with_failure(
                bytes,
                &mut selection,
                model_visitor::select_admission::<A, T::Error, V, C>,
            )
        };
        if failure.is_some() {
            return Err(model_visitor::ReportedModelFailure);
        }
        match precision_wire_model::model_projection_checkpoint::<Infallible>() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            Err(source) => {
                return model_visitor::report_new(
                    outer_capture,
                    failure,
                    ModelSourceError::from(source.map_domain(|never| match never {})),
                );
            }
        }
        let Some(mut scope) = support else {
            return Ok(Projection::Stopped);
        };
        let replay_bytes = sized!({
            let checkpoint_slot = size_of::<
                Option<
                    super::checked_source_checkpoint::CheckedSourceCheckpoint<
                        '_,
                        '_,
                        'resources,
                        A,
                        C,
                    >,
                >,
            >();
            let checked = if self.checkpoint.is_some() {
                checkpoint_slot.saturating_sub(size_of::<
                    super::checked_source_checkpoint::CheckedSourceCheckpoint<
                        '_,
                        '_,
                        'resources,
                        A,
                        C,
                    >,
                >())
            } else {
                checkpoint_slot
            };
            // The direct visit's reply is consumed before the outer typed
            // boundary returns, and that carrier moves into the method reply.
            let reply =
                size_of::<Result<Option<Projection>, model_visitor::ReportedModelFailure>>()
                    .max(size_of::<
                        Result<
                            Projection,
                            precision_wire_model::TypedFailureBoundaryError<
                                model_visitor::ReportedModelFailure,
                            >,
                        >,
                    >())
                    .max(size_of::<ReportedModelResult>());
            precision_wire_model::checked_workspace_size(
                0,
                &[
                    size_of::<precision_wire_model::TypedFailureCapture>(),
                    size_of::<(&SourceTraversal<'_, '_, 'resources, A>, usize)>(),
                    size_of::<Option<&dyn Fn() -> ControlFlow<()>>>(),
                    if Direct::DELIVERS_VALUE {
                        size_of::<model_visitor::ModelObservation<T::Error, V>>()
                    } else {
                        size_of::<Result<ControlFlow<()>, ModelProjectionError<Infallible>>>()
                    },
                    // The traversal and model entrance own their scratch grants.
                    size_of::<precision_resource_bounds::MemoryReservation<'_, 'resources, A>>(),
                    size_of::<
                        &Option<
                            super::checked_source_checkpoint::CheckedSourceCheckpoint<
                                '_,
                                '_,
                                'resources,
                                A,
                                C,
                            >,
                        >,
                    >(),
                    size_of::<&mut Option<ModelSourceError<A::Error, T::Error, V, C>>>(),
                    size_of::<&Self>(),
                    size_of::<&mut Visitor>(),
                    size_of::<&mut Direct>(),
                    size_of::<&mut MemoryReservation<'_, 'resources, A>>(),
                    checked,
                    reply,
                ],
            )
        });
        let grown = {
            // The preparation and replay share one reservation. Replay
            // state is constructed only after the preparation is released.
            let additional = replay_bytes.saturating_sub(scope.retained_bytes());
            let mut selection = (outer_capture, &mut *failure, origin.offset);
            scope.grow_with_failure(
                additional,
                &mut selection,
                model_visitor::select_admission::<A, T::Error, V, C>,
            )
        };
        if failure.is_some() {
            return Err(model_visitor::ReportedModelFailure);
        }
        match precision_wire_model::model_projection_checkpoint::<Infallible>() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            Err(source) => {
                return model_visitor::report_new(
                    outer_capture,
                    failure,
                    ModelSourceError::from(source.map_domain(|never| match never {})),
                );
            }
        }
        if grown.is_none() {
            return Ok(Projection::Stopped);
        }
        let released = scope.shrink(scope.retained_bytes() - replay_bytes);
        debug_assert!(released);
        match precision_wire_model::model_projection_checkpoint::<Infallible>() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
            Err(source) => {
                return model_visitor::report_new(
                    outer_capture,
                    failure,
                    ModelSourceError::from(source.map_domain(|never| match never {})),
                );
            }
        }
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let checked = if let Some(callback) = self.checkpoint {
                match super::checked_source_checkpoint::CheckedSourceCheckpoint::new(
                    callback,
                    capture,
                    self.memory,
                    origin.offset,
                )
                .map_err(|source| {
                    model_visitor::save_failure(failure, ModelSourceError::Source { source })
                })? {
                    ControlFlow::Continue(checked) => Some(checked),
                    ControlFlow::Break(()) => return Ok(Projection::Stopped),
                }
            } else {
                None
            };
            let checkpoint = || {
                checked
                    .as_ref()
                    .map_or(ControlFlow::Continue(()), CheckedSourceCheckpoint::check)
            };
            let ControlFlow::Continue(mut traversal) = (if checked.is_some() {
                SourceTraversal::new_checked(
                    self.bytes,
                    self.memory,
                    origin.offset,
                    capture,
                    &checkpoint,
                )
            } else {
                SourceTraversal::new(self.bytes, self.memory, origin.offset, Some(capture))
            })
            .map_err(|source| {
                model_visitor::save_failure(
                    failure,
                    ModelSourceError::Source {
                        source: source.with_checkpoint_error(),
                    },
                )
            })?
            else {
                return Ok(Projection::Stopped);
            };
            traversal.verified_document = true;
            traversal.claim_text_paths = origin.claim_text_paths;
            let mut cursor = match SourceCursor::new(&traversal, origin.offset) {
                Ok(ControlFlow::Continue(cursor)) => cursor,
                Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
                Err(source) => {
                    return Err(model_visitor::save_failure(
                        failure,
                        ModelSourceError::Source {
                            source: traversal
                                .failure
                                .borrow_mut()
                                .take()
                                .unwrap_or_else(|| SourceError::from(source))
                                .with_checkpoint_error(),
                        },
                    ));
                }
            };
            cursor.consumed_depth = origin.consumed_depth;
            let check_progress = {
                let traversal = &traversal;
                move |offset| traversal.checkpoint_at(offset)
            };
            let binding_bytes =
                size_of::<(ChargedPass<'_, '_, 'resources, A, ()>, SourceContext<'_>)>().max(
                    size_of::<(
                        Option<()>,
                        &precision_wire_model::TypedFailureCapture,
                        &mut Option<ModelSourceError<A::Error, T::Error, V, C>>,
                        usize,
                    )>(),
                ) as u64;
            // Extend the original replay grant for the account and context.
            let binding = {
                let mut selection = (capture, &mut *failure, origin.offset);
                scope.grow_with_failure(
                    binding_bytes,
                    &mut selection,
                    model_visitor::select_admission::<A, T::Error, V, C>,
                )
            };
            if failure.is_some() {
                return Err(model_visitor::ReportedModelFailure);
            }
            if precision_wire_model::model_projection_checkpoint::<T::Error>()
                .map_err(|source| {
                    model_visitor::save_failure(failure, ModelSourceError::from(source))
                })?
                .is_break()
            {
                return Ok(Projection::Stopped);
            }
            if binding.is_none() {
                return Ok(Projection::Stopped);
            }
            let account = ChargedPass::in_admitted_scope(
                self.memory,
                origin.offset,
                &traversal.failure,
                capture,
                &check_progress,
            );
            let context = &SourceContext::charged(&account);
            macro_rules! select_prior {
                ($pending:expr) => {{
                    if let Some(projected) = model_visitor::classify::<A, T::Error, V, C>(
                        capture,
                        checked.as_ref(),
                        &traversal,
                        origin.offset,
                        model_visitor::ModelObservation::pending($pending),
                        failure,
                    )? {
                        return Ok(projected);
                    }
                    if precision_wire_model::model_projection_checkpoint::<T::Error>()
                        .map_err(|source| {
                            model_visitor::save_failure(failure, ModelSourceError::from(source))
                        })?
                        .is_break()
                    {
                        return Ok(Projection::Stopped);
                    }
                }};
            }
            if !Direct::DELIVERS_VALUE {
                let projected = model_visitor::visit_direct::<T, A, V, C, Direct>(
                    &account,
                    &cursor,
                    context,
                    capture,
                    checked.as_ref(),
                    &mut |_| Ok(ControlFlow::Continue(())),
                    direct,
                    failure,
                )?;
                model_visitor::classify_prior::<A, T::Error, V, C>(
                    capture,
                    checked.as_ref(),
                    &traversal,
                    origin.offset,
                    failure,
                )?;
                if precision_wire_model::model_projection_checkpoint::<Infallible>()
                    .map_err(|source| {
                        model_visitor::save_failure(
                            failure,
                            ModelSourceError::from(source.map_domain(|never| match never {})),
                        )
                    })?
                    .is_break()
                {
                    return Ok(Projection::Stopped);
                }
                return Ok(projected);
            }
            let support_bytes = model_visitor::support_bytes::<A>();
            let pending = support_bytes.as_ref().err().map(|source| {
                precision_wire_model::ModelVisitError::Model(
                    precision_wire_model::ModelProjectionError::<T::Error>::from(*source),
                )
            });
            select_prior!(pending);
            let Ok(support_bytes) = support_bytes else {
                return Ok(Projection::Stopped);
            };
            let support = account.reserve_local(support_bytes);
            select_prior!(None);
            let Some(mut support) = support else {
                return Ok(Projection::Stopped);
            };
            let constructor = model_visitor::visitor::<A, Visitor, V>;
            let sizes = model_visitor::sizes(constructor);
            let pending = sizes.as_ref().err().map(|source| {
                precision_wire_model::ModelVisitError::Model(
                    precision_wire_model::ModelProjectionError::<T::Error>::from(*source),
                )
            });
            select_prior!(pending);
            let Ok((resident_bytes, setup_bytes)) = sizes else {
                return Ok(Projection::Stopped);
            };
            let released = support.shrink(model_visitor::sizing_workspace_bytes());
            debug_assert!(released);
            select_prior!(None);
            let resident = account.reserve_local(resident_bytes);
            select_prior!(None);
            let Some(resident) = resident else {
                return Ok(Projection::Stopped);
            };
            let setup = account.reserve_local(setup_bytes);
            select_prior!(None);
            let Some(setup) = setup else {
                return Ok(Projection::Stopped);
            };
            let mut callback = constructor(model_visitor::VisitorState {
                context,
                traversal: &traversal,
                visitor,
            });
            drop(setup);
            select_prior!(None);
            drop(support);
            select_prior!(None);
            if T::SOURCE_CONTRACT == precision_wire_model::SourceContract::Direct {
                let outcome = model_visitor::visit_direct::<T, A, V, C, Direct>(
                    &account,
                    &cursor,
                    context,
                    capture,
                    checked.as_ref(),
                    &mut callback,
                    direct,
                    failure,
                );
                drop(callback);
                drop(resident);
                let projected = outcome?;
                select_prior!(None);
                return Ok(projected);
            }
            let projected = if let Some(constructed) = direct.project_source_value(context, &cursor)
            {
                constructed
            } else if T::SOURCE_CONTRACT == precision_wire_model::SourceContract::Buffered {
                precision_wire_model::try_project_local_acquired_model_value::<T, _, V>(
                    context,
                    &cursor,
                    &mut callback,
                )
            } else {
                match context.local_source_checkpoint() {
                    Ok(Some(ControlFlow::Continue(()))) => {
                        precision_wire_model::try_project_local_model_value::<T, _, V>(
                            context,
                            &cursor,
                            &mut callback,
                        )
                    }
                    Ok(Some(ControlFlow::Break(()))) => Ok(Projection::Stopped),
                    Err(source) => {
                        Err(precision_wire_model::ModelProjectionError::from(source).into())
                    }
                    Ok(None) => {
                        let factory_bytes =
                            precision_wire_model::value_model_visit_factory_bytes::<T, _, V>(
                                &cursor,
                            )
                            .and_then(|bytes| {
                                precision_wire_model::checked_workspace_size(
                                    bytes,
                                    &[
                                        size_of::<
                                            Option<
                                                precision_resource_bounds::MemoryReservation<
                                                    '_,
                                                    '_,
                                                    A,
                                                >,
                                            >,
                                        >(),
                                        size_of::<
                                            precision_resource_bounds::MemoryReservation<'_, '_, A>,
                                        >(),
                                    ],
                                )
                            });
                        let pending = factory_bytes.as_ref().err().map(|source| {
                            precision_wire_model::ModelVisitError::Model(
                                precision_wire_model::ModelProjectionError::<T::Error>::from(
                                    *source,
                                ),
                            )
                        });
                        select_prior!(pending);
                        let Ok(factory_bytes) = factory_bytes else {
                            return Ok(Projection::Stopped);
                        };
                        let factory = account.reserve_local(factory_bytes);
                        select_prior!(None);
                        let Some(factory) = factory else {
                            return Ok(Projection::Stopped);
                        };
                        let bootstrap =
                            precision_wire_model::prepare_value_model_visit::<T, _, V>(context);
                        let bootstrap = match bootstrap {
                            Ok(ControlFlow::Continue(bootstrap)) => bootstrap,
                            Ok(ControlFlow::Break(())) => {
                                select_prior!(None);
                                return Ok(Projection::Stopped);
                            }
                            Err(source) => {
                                select_prior!(Some(source));
                                return Ok(Projection::Stopped);
                            }
                        };
                        drop(factory);
                        select_prior!(None);
                        precision_wire_model::try_project_model_value::<T, _, V>(
                            bootstrap,
                            &cursor,
                            &mut callback,
                        )
                    }
                }
            };
            drop(callback);
            let outcome = model_visitor::classify::<A, T::Error, V, C>(
                capture,
                checked.as_ref(),
                &traversal,
                origin.offset,
                model_visitor::ModelObservation::Delivered(projected),
                failure,
            );
            drop(resident);
            match outcome? {
                Some(projected) => {
                    select_prior!(None);
                    Ok(projected)
                }
                None => Ok(Projection::Stopped),
            }
        });
        let retired = scope.shrink(scope.retained_bytes() - replay_bytes);
        debug_assert!(retired);
        let outcome = match outcome {
            Ok(projected) => Ok(projected),
            Err(source) => {
                if matches!(
                    source,
                    precision_wire_model::TypedFailureBoundaryError::Unreported
                ) || failure.is_none()
                {
                    *failure = Some(ModelSourceError::Source {
                        source: SourceError::UnreportedTypedFailure,
                    });
                }
                model_visitor::transfer_failure(outer_capture, failure)
            }
        };
        drop(scope);
        if outcome.is_ok() {
            match precision_wire_model::model_projection_checkpoint::<T::Error>() {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => return Ok(Projection::Stopped),
                Err(source) => {
                    return model_visitor::report_new(
                        outer_capture,
                        failure,
                        ModelSourceError::from(source),
                    );
                }
            }
        }
        outcome
    }

    /// The source from `offset` on.
    ///
    /// # Panics
    ///
    /// When `offset` lies past the source, which no position read from this document does.
    #[expect(
        clippy::indexing_slicing,
        reason = "offsets are positions read from this document"
    )]
    pub(in crate::codec) fn tail_at(&self, offset: usize) -> &'source [u8] {
        &self.bytes[offset..]
    }

    /// Exact root token start and immediate root endpoint.
    #[must_use]
    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CountSink, EmissionError, EmissionMode, ModelSourceError, emit_scoped};
    use precision_bounded_text::{BoundedText, BoundedTextSourceError, TextKind, TextShape};
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn local_model_action_keeps_the_original_account_and_checkpoint() {
        use std::{cell::Cell, io};

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let retained = memory.reserve(32).unwrap();
        let expired = Cell::new(false);
        let checkpoint = || {
            if expired.get() {
                Err(io::Error::from(io::ErrorKind::TimedOut))
            } else {
                Ok(())
            }
        };
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(br#"{"status":true}"#, &memory, &checkpoint).unwrap()
        else {
            panic!("checked source stopped")
        };
        let position = precision_wire_model::SourcePosition::new(10);
        let mut fact = None;
        let result = document.with_member_model_action::<bool, Infallible>(
            position,
            1,
            &mut |operation, node, deliver| {
                assert!(matches!(node, SourceNode::Boolean(true)));
                let grant = operation.context().reserve(1, 16).unwrap();
                assert!(memory.retained_bytes() > 48);
                let projected = deliver(&()).into();
                fact = Some(true);
                drop(grant);
                Ok(projected)
            },
            &mut |_, _| Ok(ControlFlow::Continue(())),
        );
        assert!(matches!(result, Ok(Projection::Completed)));
        assert_eq!(fact, Some(true));
        assert_eq!(memory.retained_bytes(), 32);

        expired.set(true);
        let result = document.with_member_model_action::<bool, Infallible>(
            position,
            1,
            &mut |_, _, _| panic!("action after the original checkpoint refused"),
            &mut |_, _| panic!("consumer after the original checkpoint refused"),
        );
        assert!(matches!(result, Err(ModelSourceError::Source {
            source: SourceError::Checkpoint { offset: 10, source },
        }) if source.kind() == io::ErrorKind::TimedOut));
        assert_eq!(memory.retained_bytes(), 32);
        drop(retained);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn member_verdict_observes_the_original_checkpoint_after_evaluation() {
        use std::{cell::Cell, io};

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let expired = Cell::new(false);
        let checkpoint = || {
            if expired.get() {
                Err(io::Error::from(io::ErrorKind::TimedOut))
            } else {
                Ok(())
            }
        };
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(br#"{"status":true}"#, &memory, &checkpoint).unwrap()
        else {
            panic!("checked source stopped")
        };
        let position = precision_wire_model::SourcePosition::new(10);
        let read = |expire| {
            // A distinct preparation charge is observable independently of the replay.
            let preparation_bytes = 16 * 1024;
            let mut preparation = memory.reserve(preparation_bytes).unwrap();
            let mut temporary = preparation_bytes;
            document.with_member_verdict::<bool>(
                position,
                1,
                None,
                &mut |operation, node| {
                    assert!(matches!(node, SourceNode::Boolean(true)));
                    let _grant = operation.context().reserve(1, 16).unwrap();
                    assert!(memory.retained_bytes() > 48);
                    assert!(memory.retained_bytes() < preparation_bytes);
                    expired.set(expire);
                    Ok(Projection::Completed)
                },
                Some((&mut preparation, &mut temporary)),
            )
        };
        assert!(matches!(read(false), Ok(Projection::Completed)));
        assert!(matches!(read(true), Err(ModelSourceError::Source {
            source: SourceError::Checkpoint { offset: 10, source },
        }) if source.kind() == io::ErrorKind::TimedOut));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn proved_member_uses_the_original_account_and_final_checkpoint() {
        use precision_resource_bounds::ResourceBoundError;
        use precision_wire_model::{SourceModel, SourcePosition};
        use std::io;

        type Reply = Result<
            ControlFlow<(), bool>,
            ModelSourceError<
                ResourceBoundError,
                <bool as SourceModel>::Error,
                Infallible,
                io::Error,
            >,
        >;
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let expired = Cell::new(false);
        let checkpoint = || {
            if expired.get() {
                Err(io::Error::from(io::ErrorKind::TimedOut))
            } else {
                Ok(())
            }
        };
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(br#"{"status":true}"#, &memory, &checkpoint).unwrap()
        else {
            panic!("checked source stopped")
        };
        let mut frame = memory.reserve(size_of::<Reply>() as u64).unwrap();
        let retained = memory.retained_bytes();
        let position = SourcePosition::new(10);
        for expire in [false, true] {
            let result =
                document.with_proved_member::<bool, _>(position, &mut frame, 0, |context| {
                    let _grant = context.reserve(1, 16).unwrap();
                    assert!(memory.retained_bytes() >= retained + 16);
                    expired.set(expire);
                    Ok(ControlFlow::Continue(true))
                });
            if expire {
                assert!(matches!(result, Err(ModelSourceError::Source {
                    source: SourceError::Checkpoint { offset: 10, source },
                }) if source.kind() == io::ErrorKind::TimedOut));
            } else {
                assert!(matches!(result, Ok(ControlFlow::Continue(true))));
            }
            assert_eq!(memory.retained_bytes(), retained);
        }
        drop(frame);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn inert_member_replays_the_same_original_checkpoint_causes() {
        use precision_resource_bounds::ResourceBoundError;
        use precision_wire_model::{SourceModel, SourcePosition};
        use std::io;

        type Reply = Result<
            ControlFlow<(), bool>,
            ModelSourceError<
                ResourceBoundError,
                <bool as SourceModel>::Error,
                Infallible,
                io::Error,
            >,
        >;
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let calls = Cell::new(0);
        let refuse = Cell::new(None);
        let checkpoint = || {
            let call = calls.get() + 1;
            calls.set(call);
            if refuse.get() == Some(call) {
                Err(io::Error::from(io::ErrorKind::Interrupted))
            } else {
                Ok(())
            }
        };
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(br#"{"status":true}"#, &memory, &checkpoint).unwrap()
        else {
            panic!("checked source stopped")
        };
        let mut frame = memory.reserve(size_of::<Reply>() as u64).unwrap();
        let retained = memory.retained_bytes();
        let position = SourcePosition::new(10);
        let sequence_item = SourcePosition::new(11);
        let outcome = |reply: Reply| match reply {
            Ok(ControlFlow::Continue(true)) => None,
            Err(ModelSourceError::Source {
                source: SourceError::Checkpoint { offset, source },
            }) if source.kind() == io::ErrorKind::Interrupted => Some(offset),
            other => panic!("unexpected source reply: {other:?}"),
        };
        for failure in [None, Some(1), Some(2), Some(3), Some(4)] {
            refuse.set(failure);
            calls.set(0);
            let ordinary =
                document.with_proved_member::<bool, _>(position, &mut frame, 0, |context| {
                    if context.checkpoint()?.is_break()
                        || context.checkpoint_at(sequence_item)?.is_break()
                    {
                        return Ok(ControlFlow::Break(()));
                    }
                    Ok(ControlFlow::Continue(true))
                });
            let expected = (outcome(ordinary), calls.get());
            assert_eq!(memory.retained_bytes(), retained);
            calls.set(0);
            let inert = document.with_inert_member_checkpoints::<bool, _>(
                position,
                &mut frame,
                (0, 0),
                |_, original| {
                    let checked = original
                        .check(None)
                        .and_then(|flow| match flow {
                            ControlFlow::Break(()) => Ok(flow),
                            ControlFlow::Continue(()) => original.check(Some(sequence_item)),
                        })
                        .map_err(|source| {
                            ModelSourceError::from(ModelProjectionError::<
                                <bool as SourceModel>::Error,
                            >::from(source))
                        })?;
                    Ok(checked.map_continue(|()| true))
                },
            );
            assert_eq!((outcome(inert), calls.get()), expected);
            assert_eq!(memory.retained_bytes(), retained);
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    #[test]
    fn inert_member_selects_zero_entry_refusal_before_scope_completion() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};
        use precision_wire_model::SourceModel;
        use std::{
            io,
            sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            },
        };

        #[derive(Debug, thiserror::Error)]
        #[error("the provider refused source entries")]
        struct EntryUnavailable(Arc<AtomicBool>);

        impl Drop for EntryUnavailable {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }

        #[derive(Debug, thiserror::Error)]
        enum EntryError {
            #[error(transparent)]
            Bound(#[from] ResourceBoundError),
            #[error(transparent)]
            Unavailable(EntryUnavailable),
        }

        #[derive(Default)]
        struct Admission<'capture> {
            bounds: ResourceBounds,
            armed: Cell<bool>,
            admissions: Cell<u32>,
            prior: Option<&'capture precision_wire_model::TypedFailureCapture>,
            discarded: Arc<AtomicBool>,
        }

        impl ResourceAdmission for Admission<'_> {
            type Error = EntryError;
            type Registration = ();

            fn resource_refusal(&self, source: ResourceBoundError) -> Self::Error {
                source.into()
            }

            fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
                if bound == ResourceBound::EntryCount && self.armed.get() {
                    assert_eq!(attempted, 0);
                    self.admissions.set(self.admissions.get() + 1);
                    if let Some(prior) = self.prior {
                        assert_eq!(prior.capture(), Ok(true));
                    }
                    return Err(EntryError::Unavailable(EntryUnavailable(Arc::clone(
                        &self.discarded,
                    ))));
                }
                self.bounds.check(bound, attempted).map_err(Into::into)
            }

            fn checked_total(
                &self,
                bound: ResourceBound,
                current: u64,
                additional: u64,
            ) -> Result<u64, Self::Error> {
                self.bounds
                    .checked_total(bound, current, additional)
                    .map_err(Into::into)
            }

            fn admit_source_scratch(
                &self,
                current: u64,
                additional: u64,
                registration: &mut (),
            ) -> Result<(), Self::Error> {
                self.admit_live_memory(current, additional, registration)
            }

            fn live_memory_admission_is_passive(&self) -> bool {
                true
            }
            fn shares_live_and_source_admission(&self) -> bool {
                true
            }
            fn local_source_checkpoint_is_inert(&self) -> bool {
                true
            }
            fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
                Some(Ok(()))
            }

            fn prepare_diagnostic_retention(
                &self,
                reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
                resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
            ) -> Result<(), Self::Error> {
                reservations.continue_live(resume);
                Ok(())
            }
        }

        type Reply = Result<
            ControlFlow<(), bool>,
            ModelSourceError<EntryError, <bool as SourceModel>::Error, Infallible, Infallible>,
        >;
        for earlier in [false, true] {
            let outcome =
                precision_wire_model::with_typed_failure_scope(|prior| -> Result<(), io::Error> {
                    let admission = Admission {
                        prior: earlier.then_some(prior),
                        ..Admission::default()
                    };
                    let memory = ScopedMemory::new(&admission);
                    let callbacks = Cell::new(0);
                    let checkpoint = || {
                        callbacks.set(callbacks.get() + 1);
                        Ok::<(), Infallible>(())
                    };
                    let ControlFlow::Continue(document) =
                        SourceDocument::parse_checked(br#"{"status":true}"#, &memory, &checkpoint)
                            .unwrap()
                    else {
                        panic!("checked source stopped")
                    };
                    let mut frame = memory.reserve(size_of::<Reply>() as u64).unwrap();
                    let retained = memory.retained_bytes();
                    admission.armed.set(true);
                    callbacks.set(0);
                    let result = document.with_inert_member_checkpoints::<bool, _>(
                        precision_wire_model::SourcePosition::new(10),
                        &mut frame,
                        (0, 0),
                        |memory, original| {
                            let entered = original.admit_empty(memory);
                            assert_eq!(original.capture.owns_stop(), !earlier);
                            assert_eq!(admission.discarded.load(Ordering::Relaxed), earlier);
                            Ok(entered?.map_continue(|()| true))
                        },
                    );
                    assert_eq!(admission.admissions.get(), 1);
                    assert_eq!(callbacks.get(), 1, "only the entry checkpoint ran");
                    assert_eq!(memory.retained_bytes(), retained);
                    if earlier {
                        assert!(matches!(result, Ok(ControlFlow::Break(()))));
                        return Err(io::Error::from(io::ErrorKind::Interrupted));
                    }
                    assert!(matches!(
                        result,
                        Err(ModelSourceError::Source {
                            source: SourceError::Admission {
                                offset: 10,
                                source: EntryError::Unavailable(_)
                            },
                        })
                    ));
                    Ok(())
                });
            if earlier {
                assert!(
                    matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                    if source.kind() == io::ErrorKind::Interrupted)
                );
            } else {
                assert!(outcome.is_ok());
            }
        }
    }

    #[test]
    fn model_consumer_uses_the_original_source_account_with_live_sibling() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(1).unwrap();
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let mut delivered = false;
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                let _grant = context.reserve(1, 1).unwrap();
                assert!(memory.retained_bytes() > 1);
                delivered = true;
                Ok(ControlFlow::Continue(()))
            });
        assert!(matches!(outcome, Ok(Projection::Completed)));
        assert!(delivered);
        assert_eq!(memory.retained_bytes(), 1);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_grant_completes_sibling_release_inside_the_original_admission() {
        use crate::codec::scratch_reservation_test_support::SourceReentryAdmission;

        let admission = SourceReentryAdmission::new();
        let memory = ScopedMemory::new(&admission);
        let mut sibling = memory.reserve(1).unwrap();
        admission.set_sibling(sibling.detach().unwrap());
        drop(sibling);
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let mut delivered = false;
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                admission.arm();
                let grant = context.reserve(1, 1).unwrap();
                assert!(admission.released());
                delivered = true;
                drop(grant);
                Ok(ControlFlow::Continue(()))
            });
        assert!(matches!(outcome, Ok(Projection::Completed)));
        assert!(delivered);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_grant_releases_same_context_sibling_during_admission() {
        use crate::codec::scratch_reservation_test_support::{
            SourceReentryAdmission, with_source_admission_action,
        };
        use std::cell::{Cell, RefCell};

        let admission = SourceReentryAdmission::new();
        let memory = ScopedMemory::new(&admission);
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let released = Cell::new(false);
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                let sibling = RefCell::new(Some(context.reserve(1, 1).unwrap()));
                let action = || {
                    let grant = sibling
                        .borrow_mut()
                        .take()
                        .expect("same context sibling is live");
                    drop(grant);
                    released.set(true);
                };
                admission.arm();
                with_source_admission_action(&action, || {
                    let grant = context.reserve(1, 1).unwrap();
                    assert!(released.get());
                    assert!(sibling.borrow().is_none());
                    drop(grant);
                });
                Ok(ControlFlow::Continue(()))
            });
        assert!(matches!(outcome, Ok(Projection::Completed)));
        assert!(released.get());
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_grant_completes_same_context_nested_reservation_during_admission() {
        use crate::codec::scratch_reservation_test_support::{
            SourceReentryAdmission, with_source_admission_action,
        };
        use std::cell::{Cell, RefCell};

        let admission = SourceReentryAdmission::new();
        let memory = ScopedMemory::new(&admission);
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let nested_completed = Cell::new(false);
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                let nested_grant = RefCell::new(None);
                let action = || {
                    let nested = context.reserve(1, 1).unwrap();
                    let previous = nested_grant.borrow_mut().replace(nested);
                    assert!(previous.is_none());
                    nested_completed.set(true);
                };
                admission.arm();
                with_source_admission_action(&action, || {
                    let outer = context.reserve(1, 1).unwrap();
                    assert!(nested_completed.get());
                    assert!(admission.distinct_nested_slot());
                    assert!(nested_grant.borrow().is_some());
                    drop(outer);
                });
                drop(nested_grant.into_inner());
                Ok(ControlFlow::Continue(()))
            });
        assert!(matches!(outcome, Ok(Projection::Completed)));
        assert!(nested_completed.get());
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_grant_keeps_completed_nested_work_when_outer_admission_refuses() {
        use crate::codec::scratch_reservation_test_support::{
            SourceReentryAdmission, with_source_admission_action,
        };
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};
        use std::cell::{Cell, RefCell};

        let admission = SourceReentryAdmission::new();
        let memory = ScopedMemory::new(&admission);
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let nested_completed = Cell::new(false);
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                let nested_grant = RefCell::new(None);
                let action = || {
                    let nested = context.reserve(1, 1).unwrap();
                    let previous = nested_grant.borrow_mut().replace(nested);
                    assert!(previous.is_none());
                    nested_completed.set(true);
                };
                admission.arm_refusal();
                with_source_admission_action(&action, || assert!(context.reserve(1, 1).is_err()));
                assert!(nested_completed.get());
                assert!(admission.distinct_nested_slot());
                assert!(nested_grant.borrow().is_some());
                drop(nested_grant.into_inner());
                Ok(ControlFlow::Break(()))
            });
        assert!(nested_completed.get());
        assert!(matches!(outcome, Err(ModelSourceError::Source {
            source: SourceError::Admission {
                source: ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory, limit, attempted,
                }, ..
            }
        }) if attempted == limit + 1));
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_grant_preserves_nested_refusal_before_outer_completion() {
        use crate::codec::scratch_reservation_test_support::{
            SourceReentryAdmission, with_source_admission_action,
        };
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};
        use std::cell::Cell;

        let admission = SourceReentryAdmission::new();
        let memory = ScopedMemory::new(&admission);
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let nested_refused = Cell::new(false);
        let outer_completed = Cell::new(false);
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                let action = || {
                    assert!(context.reserve(1, 1).is_err());
                    nested_refused.set(true);
                };
                admission.arm_nested_refusal();
                with_source_admission_action(&action, || {
                    if let Ok(grant) = context.reserve(1, 1) {
                        outer_completed.set(true);
                        drop(grant);
                    }
                });
                Ok(ControlFlow::Break(()))
            });
        assert!(nested_refused.get());
        assert!(admission.distinct_nested_slot());
        assert!(!outer_completed.get());
        assert!(matches!(outcome, Err(ModelSourceError::Source {
            source: SourceError::Admission {
                source: ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory, limit, attempted,
                }, ..
            }
        }) if attempted == limit + 1));
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_grant_unwind_preserves_an_existing_same_context_sibling() {
        use crate::codec::scratch_reservation_test_support::{
            SourceReentryAdmission, with_source_admission_action,
        };

        let admission = SourceReentryAdmission::new();
        let memory = ScopedMemory::new(&admission);
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                let sibling = context.reserve(1, 1).unwrap();
                let before = memory.retained_bytes();
                let action = || panic!("source admission unwind");
                admission.arm();
                let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    with_source_admission_action(&action, || {
                        let _outer = context.reserve(1, 1);
                    });
                }));
                assert!(unwind.is_err());
                assert_eq!(memory.retained_bytes(), before);
                drop(sibling);
                Ok(ControlFlow::Continue(()))
            });
        assert!(matches!(outcome, Ok(Projection::Completed)));
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_grant_reentry_uses_live_original_producer_registrations() {
        use crate::codec::scratch_reservation_test_support::{
            RegisteredReentryAdmission, with_source_admission_action,
        };
        use precision_resource_bounds::{
            BoundDeclarations, BoundRole, ResourceBound, ResourceRunOwner, ResourceUsage,
        };
        use std::cell::{Cell, RefCell};

        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Identity)]
            .into_iter()
            .collect();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
        let parent = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let parent_run = parent.resources();
        let parent_usage = ResourceUsage::default();
        let (producer, _) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &parent_run,
            &parent_usage,
            &mut || Ok::<_, std::io::Error>(()),
        )
        .unwrap();
        let admission = RegisteredReentryAdmission::new(producer.resources());
        let memory = ScopedMemory::new(&admission);
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let nested_completed = Cell::new(false);
        let sibling_released = Cell::new(false);
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                let sibling = RefCell::new(Some(context.reserve(1, 1).unwrap()));
                let action = || {
                    let grant = sibling
                        .borrow_mut()
                        .take()
                        .expect("same context sibling is live");
                    drop(grant);
                    sibling_released.set(true);
                    let nested = context.reserve(1, 1).unwrap();
                    nested_completed.set(true);
                    drop(nested);
                };
                admission.arm();
                with_source_admission_action(&action, || {
                    let outer = context.reserve(1, 1).unwrap();
                    assert!(nested_completed.get());
                    assert!(sibling_released.get());
                    assert!(admission.observed_live_registrations());
                    drop(outer);
                });
                let before_unwind = memory.retained_bytes();
                let entered = Cell::new(false);
                let unwind_action = || {
                    entered.set(true);
                    panic!("registered source admission unwind");
                };
                admission.arm();
                let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    with_source_admission_action(&unwind_action, || {
                        let _outer = context.reserve(1, 1);
                    });
                }));
                assert!(unwind.is_err());
                assert!(entered.get());
                assert_eq!(memory.retained_bytes(), before_unwind);
                Ok(ControlFlow::Continue(()))
            });
        assert!(matches!(outcome, Ok(Projection::Completed)));
        assert!(nested_completed.get());
        assert!(sibling_released.get());
        assert!(admission.observed_live_registrations());
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_grant_preserves_nested_producer_work_after_outer_refusal() {
        use crate::codec::scratch_reservation_test_support::{
            RegisteredReentryAdmission, with_source_admission_action,
        };
        use precision_resource_bounds::{
            BoundDeclarations, BoundRole, ResourceBound, ResourceBoundError, ResourceRunError,
            ResourceRunOwner, ResourceUsage,
        };
        use std::cell::{Cell, RefCell};

        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Identity)]
            .into_iter()
            .collect();
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PassMemory, u64::MAX);
        let parent = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        let parent_run = parent.resources();
        let parent_usage = ResourceUsage::default();
        let (producer, _) = ResourceRunOwner::new_producer(
            &bounds,
            &declarations,
            &parent_run,
            &parent_usage,
            &mut || Ok::<_, std::io::Error>(()),
        )
        .unwrap();
        let admission = RegisteredReentryAdmission::new(producer.resources());
        let memory = ScopedMemory::new(&admission);
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let nested_completed = Cell::new(false);
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                let nested_grant = RefCell::new(None);
                let action = || {
                    let nested = context.reserve(1, 1).unwrap();
                    let previous = nested_grant.borrow_mut().replace(nested);
                    assert!(previous.is_none());
                    nested_completed.set(true);
                };
                admission.arm_refusal();
                with_source_admission_action(&action, || assert!(context.reserve(1, 1).is_err()));
                assert!(nested_completed.get());
                assert!(admission.observed_live_registrations());
                assert!(nested_grant.borrow().is_some());
                drop(nested_grant.into_inner());
                Ok(ControlFlow::Break(()))
            });
        assert!(nested_completed.get());
        assert!(matches!(outcome, Err(ModelSourceError::Source {
            source: SourceError::Admission {
                source: ResourceRunError::Resource(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory, limit, attempted,
                }), ..
            }
        }) if attempted == limit + 1));
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_grant_accepts_zero_product_and_releases_its_control_storage() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let mut delivered = false;
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                let grant = context.reserve(0, u64::MAX).unwrap();
                delivered = true;
                drop(grant);
                Ok(ControlFlow::Continue(()))
            });
        assert!(matches!(outcome, Ok(Projection::Completed)));
        assert!(delivered);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_grant_reports_original_multiplication_overflow() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let mut attempted = false;
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                assert!(context.reserve(u64::MAX, 2).is_err());
                attempted = true;
                Ok(ControlFlow::Break(()))
            });
        assert!(attempted);
        assert!(matches!(
            outcome,
            Err(ModelSourceError::Source {
                source: SourceError::Admission {
                    source: ResourceBoundError::MultiplicationOverflow {
                        bound: ResourceBound::PassMemory,
                        multiplicand: u64::MAX,
                        multiplier: 2,
                        maximum: u64::MAX,
                    },
                    ..
                }
            })
        ));
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn source_grant_preserves_a_stop_selected_inside_its_own_admission() {
        use precision_resource_bounds::{LiveMemoryReservation, ResourceBound, ResourceBoundError};
        use std::cell::Cell;

        struct Admission<'a> {
            bounds: ResourceBounds,
            capture: &'a precision_wire_model::TypedFailureCapture,
            armed: Cell<bool>,
            attempted: Cell<bool>,
            refuse: bool,
        }
        impl ResourceAdmission for Admission<'_> {
            type Error = ResourceBoundError;
            type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;

            fn prepare_diagnostic_retention(
                &self,
                reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
                resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
            ) -> Result<(), Self::Error> {
                reservations.continue_live(resume);
                Ok(())
            }
            fn resource_refusal(&self, source: ResourceBoundError) -> Self::Error {
                source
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
                self.bounds.checked_total(bound, current, additional)
            }
            fn admit_source_scratch(
                &self,
                current: u64,
                additional: u64,
                _: &mut Option<LiveMemoryReservation>,
            ) -> Result<(), Self::Error> {
                if self.armed.replace(false) {
                    self.attempted.set(true);
                    assert_eq!(self.capture.capture(), Ok(true));
                    if self.refuse {
                        return Err(ResourceBoundError::AccountingOverflow {
                            bound: ResourceBound::PassMemory,
                            current,
                            additional,
                        });
                    }
                }
                self.checked_total(ResourceBound::PassMemory, current, additional)
                    .map(|_| ())
            }
        }

        for refuse in [false, true] {
            let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
                let admission = Admission {
                    bounds: ResourceBounds::default(),
                    capture,
                    armed: Cell::new(false),
                    attempted: Cell::new(false),
                    refuse,
                };
                let memory = ScopedMemory::new(&admission);
                let sibling = memory.reserve(1).unwrap();
                let document = SourceDocument::parse(b"true", &memory).unwrap();
                let mut delivered = false;
                let result = document.with_model_context::<bool, std::convert::Infallible>(
                    &mut |context, _| {
                        admission.armed.set(true);
                        assert!(context.reserve(1, 1).is_err());
                        assert!(admission.attempted.get());
                        delivered = true;
                        Ok(ControlFlow::Break(()))
                    },
                );
                assert!(matches!(result, Ok(Projection::Stopped)));
                assert!(delivered);
                assert_eq!(memory.retained_bytes(), 1);
                drop(sibling);
                assert_eq!(memory.retained_bytes(), 0);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }

    #[test]
    fn source_grant_preserves_original_refusal_after_synchronous_sibling_release() {
        use crate::codec::scratch_reservation_test_support::SourceReentryAdmission;
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};

        let admission = SourceReentryAdmission::new();
        let memory = ScopedMemory::new(&admission);
        let mut sibling = memory.reserve(1).unwrap();
        admission.set_sibling(sibling.detach().unwrap());
        drop(sibling);
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let mut attempted = false;
        let outcome =
            document.with_model_context::<bool, std::convert::Infallible>(&mut |context, _| {
                admission.arm_refusal();
                assert!(context.reserve(1, 1).is_err());
                assert!(admission.released());
                attempted = true;
                Ok(ControlFlow::Break(()))
            });
        assert!(attempted);
        assert!(matches!(outcome, Err(ModelSourceError::Source {
            source: SourceError::Admission {
                source: ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory, limit, attempted,
                }, ..
            }
        }) if attempted == limit + 1));
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    #[test]
    fn source_admission_cannot_replace_an_earlier_typed_stop() {
        use precision_resource_bounds::{LiveMemoryReservation, ResourceBound, ResourceBoundError};
        use std::cell::Cell;

        struct StoppingAdmission<'a> {
            bounds: ResourceBounds,
            capture: &'a precision_wire_model::TypedFailureCapture,
            armed: Cell<bool>,
            refused: bool,
        }
        impl ResourceAdmission for StoppingAdmission<'_> {
            type Error = ResourceBoundError;
            type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;

            fn prepare_diagnostic_retention(
                &self,
                reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
                resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
            ) -> Result<(), Self::Error> {
                reservations.continue_live(resume);
                Ok(())
            }

            fn admit_source_scratch(
                &self,
                current: u64,
                additional: u64,
                registration: &mut Option<precision_resource_bounds::LiveMemoryReservation>,
            ) -> Result<(), Self::Error> {
                self.admit_live_memory(current, additional, registration)
            }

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
                self.bounds.checked_total(bound, current, additional)
            }
            fn admit_live_memory(
                &self,
                current: u64,
                additional: u64,
                _: &mut Option<LiveMemoryReservation>,
            ) -> Result<(), Self::Error> {
                if self.armed.replace(false) {
                    assert_eq!(self.capture.capture(), Ok(true));
                    if self.refused {
                        return Err(ResourceBoundError::AccountingOverflow {
                            bound: ResourceBound::PassMemory,
                            current,
                            additional,
                        });
                    }
                }
                self.bounds
                    .checked_total(ResourceBound::PassMemory, current, additional)
                    .map(|_| ())
            }
        }

        for refused in [false, true] {
            for entrance in 0..10 {
                let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
                    let admission = StoppingAdmission {
                        bounds: ResourceBounds::default(),
                        capture,
                        armed: Cell::new(false),
                        refused,
                    };
                    let memory = ScopedMemory::new(&admission);
                    let sibling = memory.reserve(1).unwrap();
                    let document = SourceDocument::parse(b"true", &memory).unwrap();
                    admission.armed.set(true);
                    match entrance {
                        0 => assert!(matches!(
                            document.project(&mut |_, _| panic!("stopped source visitor")),
                            Ok(Projection::Stopped)
                        )),
                        1 => assert!(matches!(
                            document.with_model::<bool, std::convert::Infallible>(&mut |_| panic!(
                                "stopped model visitor"
                            )),
                            Ok(Projection::Stopped)
                        )),
                        2 => assert!(matches!(
                            document.with_model_context::<bool, std::convert::Infallible>(
                                &mut |_, _| panic!("stopped contextual visitor")
                            ),
                            Ok(Projection::Stopped)
                        )),
                        3 => {
                            let checkpoint = || Ok::<(), std::io::Error>(());
                            assert!(matches!(
                                super::super::checked_source_checkpoint::CheckedSourceCheckpoint::new(&checkpoint, capture, &memory, 0),
                                Ok(ControlFlow::Break(()))
                            ));
                        }
                        4 => assert!(matches!(
                            SourceTraversal::new(b"true", &memory, 0, Some(capture)),
                            Ok(ControlFlow::Break(()))
                        )),
                        5 | 6 => {
                            admission.armed.set(false);
                            let ControlFlow::Continue(traversal) =
                                SourceTraversal::new(b"true", &memory, 0, Some(capture)).unwrap()
                            else {
                                panic!("unexpected source stop");
                            };
                            let retained = memory.retained_bytes();
                            admission.armed.set(true);
                            if entrance == 5 {
                                assert!(matches!(
                                    SourceCursor::new(&traversal, 0),
                                    Ok(ControlFlow::Break(()))
                                ));
                            } else {
                                assert!(
                                    traversal
                                        .replay(0, &mut |_| panic!("stopped replay visitor"))
                                        .is_break()
                                );
                            }
                            assert!(traversal.failure.borrow().is_none());
                            assert_eq!(memory.retained_bytes(), retained);
                        }
                        7 => {
                            let failure = std::cell::RefCell::new(None);
                            assert!(matches!(
                                ChargedPass::new(&memory, 0, &failure, Some(capture), None),
                                Ok(ControlFlow::Break(()))
                            ));
                            assert!(failure.borrow().is_none());
                        }
                        8 => {
                            admission.armed.set(false);
                            let failure = std::cell::RefCell::new(None);
                            let ControlFlow::Continue(account) =
                                ChargedPass::new(&memory, 0, &failure, Some(capture), None)
                                    .unwrap()
                            else {
                                panic!("unexpected source stop");
                            };
                            let retained = memory.retained_bytes();
                            admission.armed.set(true);
                            assert!(matches!(
                                SourcePassContext::new(&account, &memory, 0),
                                Ok(ControlFlow::Break(()))
                            ));
                            assert!(failure.borrow().is_none());
                            assert_eq!(memory.retained_bytes(), retained);
                        }
                        _ => {
                            let checkpoint = || Ok::<(), std::io::Error>(());
                            assert!(matches!(
                                SourceDocument::parse_checked(b"true", &memory, &checkpoint),
                                Ok(ControlFlow::Break(()))
                            ));
                        }
                    }
                    assert_eq!(memory.retained_bytes(), 1);
                    drop(sibling);
                    assert_eq!(memory.retained_bytes(), 0);
                    Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
                });
                assert!(
                    matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
                );
            }
        }
    }

    #[test]
    fn model_entry_preserves_the_typed_stop_claimed_by_its_checkpoint() {
        use std::cell::Cell;

        for contextual in [false, true] {
            let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
                let bounds = ResourceBounds::default();
                let memory = ScopedMemory::new(&bounds);
                let sibling = memory.reserve(1).unwrap();
                let armed = Cell::new(false);
                let checkpoint = || {
                    if armed.get() {
                        assert_eq!(capture.capture(), Ok(true));
                        Err(std::io::Error::from(std::io::ErrorKind::TimedOut))
                    } else {
                        Ok(())
                    }
                };
                let ControlFlow::Continue(document) =
                    SourceDocument::parse_checked(b"true", &memory, &checkpoint).unwrap()
                else {
                    panic!("initial source")
                };
                armed.set(true);
                if contextual {
                    assert!(matches!(
                        document.with_model_context::<bool, std::convert::Infallible>(
                            &mut |_, _| panic!("stopped visitor")
                        ),
                        Ok(Projection::Stopped)
                    ));
                } else {
                    assert!(matches!(
                        document.with_model::<bool, std::convert::Infallible>(&mut |_| panic!(
                            "stopped visitor"
                        )),
                        Ok(Projection::Stopped)
                    ));
                }
                assert_eq!(memory.retained_bytes(), 1);
                drop(sibling);
                assert_eq!(memory.retained_bytes(), 0);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }

    #[test]
    fn model_scope_refusal_follows_preparation_and_preserves_sibling() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};

        for contextual in [false, true] {
            let admission = ScopeAdmission::builder()
                .bounds(ResourceBounds::default())
                .build();
            let memory = ScopedMemory::new(&admission);
            let sibling = memory.reserve(1).unwrap();
            let document = SourceDocument::parse(b"true", &memory).unwrap();
            admission
                .remaining
                .set(Some(if contextual { 2 } else { 3 }));
            let outcome = if contextual {
                document.with_model_context::<bool, std::convert::Infallible>(&mut |_, _| {
                    panic!("visitor after scope refusal")
                })
            } else {
                document.with_model::<bool, std::convert::Infallible>(&mut |_| {
                    panic!("visitor after scope refusal")
                })
            };
            assert!(matches!(
                outcome,
                Err(crate::codec::ModelSourceError::Source {
                    source: SourceError::Admission {
                        source: ResourceBoundError::AccountingOverflow {
                            bound: ResourceBound::PassMemory,
                            ..
                        },
                        ..
                    },
                })
            ));
            assert!(
                admission.attempted.get(),
                "the scope admission must be attempted"
            );
            assert_eq!(memory.retained_bytes(), 1);
            let mut visited = false;
            let outcome =
                document.with_model_context::<bool, std::convert::Infallible>(&mut |_, _| {
                    visited = true;
                    Ok(ControlFlow::Continue(()))
                });
            assert!(matches!(outcome, Ok(Projection::Completed)));
            assert!(visited);
            assert_eq!(memory.retained_bytes(), 1);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[derive(Debug, bon::Builder)]
    struct ScopeAdmission<'a> {
        capture: Option<&'a precision_wire_model::TypedFailureCapture>,
        bounds: ResourceBounds,
        #[builder(default)]
        remaining: std::cell::Cell<Option<usize>>,
        #[builder(default)]
        attempted: std::cell::Cell<bool>,
    }
    impl ResourceAdmission for ScopeAdmission<'_> {
        type Error = precision_resource_bounds::ResourceBoundError;
        type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;

        fn prepare_diagnostic_retention(
            &self,
            reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
            resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            reservations.continue_live(resume);
            Ok(())
        }
        fn resource_refusal(
            &self,
            source: precision_resource_bounds::ResourceBoundError,
        ) -> Self::Error {
            source
        }
        fn check(
            &self,
            bound: precision_resource_bounds::ResourceBound,
            attempted: u64,
        ) -> Result<(), Self::Error> {
            self.bounds.check(bound, attempted)
        }
        fn checked_total(
            &self,
            bound: precision_resource_bounds::ResourceBound,
            current: u64,
            additional: u64,
        ) -> Result<u64, Self::Error> {
            self.bounds.checked_total(bound, current, additional)
        }
        fn admit_live_memory(
            &self,
            current: u64,
            additional: u64,
            _: &mut Option<precision_resource_bounds::LiveMemoryReservation>,
        ) -> Result<(), Self::Error> {
            if let Some(remaining) = self.remaining.get() {
                if remaining == 0 {
                    self.remaining.set(None);
                    self.attempted.set(true);
                    if let Some(capture) = self.capture {
                        assert_eq!(capture.capture(), Ok(true));
                    }
                    return Err(
                        precision_resource_bounds::ResourceBoundError::AccountingOverflow {
                            bound: precision_resource_bounds::ResourceBound::PassMemory,
                            current,
                            additional,
                        },
                    );
                }
                self.remaining.set(Some(remaining - 1));
            }
            self.bounds
                .checked_total(
                    precision_resource_bounds::ResourceBound::PassMemory,
                    current,
                    additional,
                )
                .map(|_| ())
        }
        fn admit_source_scratch(
            &self,
            current: u64,
            additional: u64,
            registration: &mut Option<precision_resource_bounds::LiveMemoryReservation>,
        ) -> Result<(), Self::Error> {
            self.admit_live_memory(current, additional, registration)
        }
    }

    #[test]
    fn model_scope_keeps_an_earlier_stop_selected_by_admission() {
        for contextual in [false, true] {
            let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
                let admission = ScopeAdmission::builder()
                    .capture(capture)
                    .bounds(ResourceBounds::default())
                    .build();
                let memory = ScopedMemory::new(&admission);
                let sibling = memory.reserve(1).unwrap();
                let document = SourceDocument::parse(b"true", &memory).unwrap();
                admission
                    .remaining
                    .set(Some(if contextual { 2 } else { 3 }));
                let projected = if contextual {
                    document.with_model_context::<bool, std::convert::Infallible>(&mut |_, _| {
                        panic!("visitor after scope stop")
                    })
                } else {
                    document.with_model::<bool, std::convert::Infallible>(&mut |_| {
                        panic!("visitor after scope stop")
                    })
                };
                assert!(matches!(projected, Ok(Projection::Stopped)));
                assert!(
                    admission.attempted.get(),
                    "the scope admission must be attempted"
                );
                assert_eq!(memory.retained_bytes(), 1);
                drop(sibling);
                assert_eq!(memory.retained_bytes(), 0);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(matches!(
                outcome,
                Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                    if source.kind() == std::io::ErrorKind::Interrupted
            ));
        }
    }

    #[test]
    fn an_owned_model_capture_drops_under_its_grant_before_completion() {
        struct OnDrop<F: FnOnce()>(Option<F>);
        impl<F: FnOnce()> Drop for OnDrop<F> {
            fn drop(&mut self) {
                if let Some(run) = self.0.take() {
                    run();
                }
            }
        }

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(1).unwrap();
        let document = SourceDocument::parse(b"true", &memory).unwrap();
        let dropped = std::cell::Cell::new(false);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            let probe = OnDrop(Some(|| {
                assert!(memory.retained_bytes() > 1);
                dropped.set(true);
                assert_eq!(capture.capture(), Ok(true));
            }));
            let projected = document.with_model_context_started::<bool, Infallible, _, _>(
                ModelReplayOrigin::at(0, 0),
                move |_, _| {
                    let _keep_capture = &probe;
                    Ok(ControlFlow::Continue(()))
                },
                model_visitor::UseSourceModel,
                None,
                0,
            );
            assert!(matches!(projected, Ok(Projection::Stopped)));
            assert!(dropped.get());
            assert_eq!(memory.retained_bytes(), 1);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                if source.kind() == std::io::ErrorKind::Interrupted
        ));
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_document_preserves_the_original_stop_inside_a_valid_token() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let calls = std::cell::Cell::new(0);
        let checkpoint = || {
            calls.set(calls.get() + 1);
            if calls.get() == 40 {
                Err(std::io::Error::from(std::io::ErrorKind::TimedOut))
            } else {
                Ok(())
            }
        };
        let source = format!("\"{}\"", "a".repeat(1024));
        let result = SourceDocument::parse_checked(source.as_bytes(), &memory, &checkpoint);
        assert!(
            matches!(result, Err(SourceError::Checkpoint { source, .. }) if source.kind() == std::io::ErrorKind::TimedOut)
        );
        assert_eq!(calls.get(), 40);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_document_stops_scanning_when_the_checkpoint_claims_an_earlier_typed_failure() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let calls = std::cell::Cell::new(0);
        let outcome = precision_wire_model::with_typed_failure_scope(|earlier| {
            let checkpoint = || {
                calls.set(calls.get() + 1);
                if calls.get() == 40 {
                    assert_eq!(earlier.capture(), Ok(true));
                }
                Ok::<(), std::io::Error>(())
            };
            let source = format!("\"{}\"", "a".repeat(1024));
            assert!(matches!(
                SourceDocument::parse_checked(source.as_bytes(), &memory, &checkpoint),
                Ok(ControlFlow::Break(()))
            ));
            assert_eq!(calls.get(), 40);
            assert_eq!(memory.retained_bytes(), 32);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_document_does_not_admit_or_scan_after_a_prior_typed_failure() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
        let memory = ScopedMemory::new(&bounds);
        let calls = std::cell::Cell::new(0);
        let outcome = precision_wire_model::with_typed_failure_scope(|earlier| {
            assert_eq!(earlier.capture(), Ok(true));
            let checkpoint = || {
                calls.set(calls.get() + 1);
                Ok::<(), std::io::Error>(())
            };
            assert!(matches!(
                SourceDocument::parse_checked(b"null", &memory, &checkpoint),
                Ok(ControlFlow::Break(()))
            ));
            assert_eq!(calls.get(), 0);
            assert_eq!(memory.retained_bytes(), 0);
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn checked_document_checks_the_original_deadline_before_workspace_admission() {
        let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
        let memory = ScopedMemory::new(&bounds);
        let checkpoint = || Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
        let outcome = SourceDocument::parse_checked(b"null", &memory, &checkpoint);
        assert!(
            matches!(outcome, Err(SourceError::Checkpoint { offset: 0, source }) if source.kind() == std::io::ErrorKind::TimedOut)
        );
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_document_releases_its_scope_when_the_checkpoint_unwinds() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let calls = std::cell::Cell::new(0);
        let checkpoint = || {
            calls.set(calls.get() + 1);
            assert!(calls.get() < 3, "exercise checkpoint unwind");
            Ok::<(), std::io::Error>(())
        };
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = SourceDocument::parse_checked(b"null", &memory, &checkpoint);
        }));
        assert!(outcome.is_err());
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_child_resume_starts_after_the_opening_token_and_respects_visitor_stop() {
        use std::cell::Cell;

        let bounds = ResourceBounds::default();
        for continue_child in [false, true] {
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(32).unwrap();
            let armed = Cell::new(false);
            let resumed_checks = Cell::new(0);
            let checkpoint = || {
                if armed.get() {
                    resumed_checks.set(resumed_checks.get() + 1);
                    return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
                }
                Ok(())
            };
            let ControlFlow::Continue(document) =
                SourceDocument::parse_checked(b"[[0],42]", &memory, &checkpoint).unwrap()
            else {
                panic!("unexpected document stop");
            };
            let mut effects = 0;
            let result = document.project(&mut |_, root| {
                let SourceNode::Sequence(sequence) = root else {
                    panic!("array expected");
                };
                sequence.visit_element_occurrences(&mut |child| {
                    effects += 1;
                    assert_eq!(child.position().value(), 1);
                    armed.set(true);
                    if continue_child {
                        ControlFlow::Continue(())
                    } else {
                        ControlFlow::Break(())
                    }
                })
            });
            if continue_child {
                assert!(
                    matches!(result, Err(SourceError::Checkpoint { offset: 2, source })
                    if source.kind() == std::io::ErrorKind::TimedOut)
                );
                assert_eq!(resumed_checks.get(), 1);
            } else {
                assert!(matches!(result, Ok(Projection::Stopped)));
                assert_eq!(resumed_checks.get(), 0);
            }
            assert_eq!(effects, 1);
            assert_eq!(memory.retained_bytes(), 32);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn checked_member_scan_releases_only_its_growth_after_the_original_stop() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let mut frame = memory.reserve(64).unwrap();
        let active = Cell::new(false);
        let calls = Cell::new(0);
        let checkpoint = || {
            if active.get() {
                calls.set(calls.get() + 1);
                return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
            }
            Ok(())
        };
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(br#"[{"name":0}]"#, &memory, &checkpoint).unwrap()
        else {
            panic!("unexpected prior stop");
        };
        active.set(true);
        for pending_reply in [0, 64] {
            calls.set(0);
            let result = precision_wire_model::with_typed_failure_scope(|capture| {
                document.checked_member_scan(
                    1,
                    &checkpoint,
                    capture,
                    &mut frame,
                    pending_reply,
                    &mut |_, _| {
                        panic!("the source checkpoint must win before delivering a member");
                    },
                )
            });
            assert!(
                matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(
                SourceError::Checkpoint { offset: 1, source }
            )) if source.kind() == std::io::ErrorKind::TimedOut)
            );
            assert_eq!(calls.get(), 1);
            assert_eq!(frame.retained_bytes(), 64);
            assert_eq!(memory.retained_bytes(), 96);
        }
        drop(frame);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_document_replay_retains_the_first_original_checkpoint_failure() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let calls = std::cell::Cell::new(0);
        let active = std::cell::Cell::new(false);
        let checkpoint = || {
            if active.get() {
                calls.set(calls.get() + 1);
                if calls.get() == 40 {
                    return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
                }
            }
            Ok(())
        };
        let source = format!("\"{}\"", "a".repeat(1024));
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(source.as_bytes(), &memory, &checkpoint).unwrap()
        else {
            panic!("unexpected prior stop");
        };
        let mut delivered = 0;
        let outcome = document.project(&mut |_, node| {
            if let SourceNode::Text(text) = node {
                active.set(true);
                text.visit_characters(&mut |_| {
                    delivered += 1;
                    ControlFlow::Continue(())
                })
            } else {
                panic!("expected text");
            }
        });
        assert!(
            matches!(outcome, Err(SourceError::Checkpoint { source, .. }) if source.kind() == std::io::ErrorKind::TimedOut)
        );
        assert_eq!(calls.get(), 40);
        assert_eq!(delivered, 39);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn projection_context_keeps_original_siblings_and_first_admission_cause() {
        use crate::codec::scratch_reservation_test_support::{
            SourceReentryAdmission, with_source_admission_action,
        };
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};
        use std::cell::Cell;

        const SIBLING_BYTES: u64 = 64;
        const REFUSED_BYTES: u64 = SIBLING_BYTES + 1;
        let admission = SourceReentryAdmission::new();
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(SIBLING_BYTES).unwrap();
        let document = SourceDocument::parse(b"null", &memory).unwrap();
        let mut calls = 0;
        let attempted = Cell::new(None);
        let failure = document
            .project(&mut |context, root| {
                calls += 1;
                assert!(matches!(root, SourceNode::Null));
                let pass_residency = memory.retained_bytes();
                let mut first = None;
                let mut second = None;
                let measured = allocation_counter::measure(|| {
                    first = Some(context.reserve(SIBLING_BYTES, 1).unwrap());
                    second = Some(context.reserve(SIBLING_BYTES, 1).unwrap());
                });
                assert_eq!(measured.count_total, 0);
                assert_eq!(memory.retained_bytes(), pass_residency + 2 * SIBLING_BYTES);
                drop(second.take());
                assert_eq!(memory.retained_bytes(), pass_residency + SIBLING_BYTES);
                drop(first.take());
                assert_eq!(memory.retained_bytes(), pass_residency);
                admission.arm_refusal();
                with_source_admission_action(
                    &|| {
                        attempted.set(Some(memory.retained_bytes()));
                    },
                    || {
                        assert_eq!(
                            context.reserve(REFUSED_BYTES, 1).unwrap_err(),
                            precision_wire_model::ScratchRefusal
                        );
                    },
                );
                assert_eq!(
                    context.reserve(REFUSED_BYTES + 1, 1).unwrap_err(),
                    precision_wire_model::ScratchRefusal
                );
                ControlFlow::Continue(())
            })
            .unwrap_err();
        let expected_attempted = attempted
            .get()
            .expect("actual source admission was reached");
        assert!(
            matches!(
                failure,
                SourceError::Admission {
                    offset: 0,
                    source: ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit: actual,
                        attempted,
                    },
                } if attempted == expected_attempted && actual + REFUSED_BYTES == attempted
            ),
            "{failure:?}"
        );
        assert_eq!(calls, 1);
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn projection_preparation_refuses_before_visitor_and_releases_original_sibling() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};

        const SIBLING_BYTES: u64 = 32;
        let preparation_bytes =
            <SourceDocument<'_, '_, '_, ResourceBounds>>::projection_preparation_bytes().unwrap();
        let limit = SIBLING_BYTES + preparation_bytes - 1;
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(b"null", &memory).unwrap();
        let sibling = memory.reserve(SIBLING_BYTES).unwrap();
        let mut calls = 0;
        let outcome = document.project(&mut |_, _| {
            calls += 1;
            ControlFlow::Continue(())
        });
        assert!(matches!(outcome, Err(SourceError::Admission {
            source: ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory, limit: actual, attempted,
            }, ..
        }) if actual == limit && attempted == SIBLING_BYTES + preparation_bytes));
        assert_eq!(calls, 0);
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn exact_preparation_is_retained_until_scope_refusal() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};

        const SIBLING_BYTES: u64 = 32;
        let preparation_bytes =
            <SourceDocument<'_, '_, '_, ResourceBounds>>::projection_preparation_bytes().unwrap();
        let limit = SIBLING_BYTES + preparation_bytes;
        let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(b"null", &memory).unwrap();
        let sibling = memory.reserve(SIBLING_BYTES).unwrap();
        let mut calls = 0;
        let outcome = document.project(&mut |_, _| {
            calls += 1;
            ControlFlow::Continue(())
        });
        assert!(matches!(outcome, Err(SourceError::Admission {
            source: ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory, limit: actual, attempted,
            }, ..
        }) if actual == limit && attempted > limit));
        assert_eq!(calls, 0);
        assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn projection_context_preserves_entry_admission_before_later_product_failure() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};

        let bounds = ResourceBounds::builder().entry_count(2).build();
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(b"null", &memory).unwrap();
        let failure = document
            .project(&mut |context, _| {
                assert_eq!(
                    context.admit_entries(3),
                    Err(precision_wire_model::ScratchRefusal)
                );
                assert_eq!(
                    context.reserve(u64::MAX, 2).unwrap_err(),
                    precision_wire_model::ScratchRefusal
                );
                ControlFlow::Continue(())
            })
            .unwrap_err();
        assert!(matches!(
            failure,
            SourceError::Admission {
                offset: 0,
                source: ResourceBoundError::LimitReached {
                    bound: ResourceBound::EntryCount,
                    limit: 2,
                    attempted: 3,
                },
            }
        ));
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn typed_nested_source_admission_preserves_cause_and_releases_outer_projection() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};
        let bounds = ResourceBounds::builder().entry_count(2).build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(64).unwrap();
        let document = SourceDocument::parse(b"null", &memory).unwrap();
        let mut failure = None;
        let outer = precision_wire_model::project(&1_u64, &mut |_| {
            failure = Some(
                document
                    .project(&mut |context, _| {
                        assert!(context.admit_entries(3).is_err());
                        ControlFlow::Break(())
                    })
                    .unwrap_err(),
            );
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(outer, precision_wire_model::Projection::Completed);
        assert!(matches!(
            failure,
            Some(SourceError::Admission {
                source: ResourceBoundError::LimitReached {
                    bound: ResourceBound::EntryCount,
                    limit: 2,
                    attempted: 3,
                },
                ..
            })
        ));
        assert_eq!(memory.retained_bytes(), 64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[derive(Debug)]
    struct LargeText;

    impl TextKind for LargeText {
        const LABEL: &'static str = "source text";
        const MAX_BYTES: usize = 1_048_576;
        const SHAPE: TextShape = TextShape::MultiLine;
    }

    #[test]
    fn checked_model_preserves_the_original_stop_during_domain_text_validation() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let calls = std::cell::Cell::new(0);
        let limit = std::cell::Cell::new(usize::MAX);
        let checkpoint = || {
            calls.set(calls.get() + 1);
            if calls.get() == limit.get() {
                Err(std::io::Error::from(std::io::ErrorKind::TimedOut))
            } else {
                Ok(())
            }
        };
        let source = format!("\"{}\"", "a".repeat(1024));
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(source.as_bytes(), &memory, &checkpoint).unwrap()
        else {
            panic!("unexpected prior stop");
        };
        calls.set(0);
        assert_eq!(
            document
                .project(&mut |_, _| ControlFlow::Continue(()))
                .unwrap(),
            Projection::Completed
        );
        let root_scan_calls = calls.get();
        calls.set(0);
        limit.set(root_scan_calls + 40);
        let mut effects = 0;
        let outcome = document.with_model::<BoundedText<LargeText>, Infallible>(&mut |_| {
            effects += 1;
            Ok(ControlFlow::Continue(()))
        });
        assert!(
            matches!(outcome, Err(ModelSourceError::Source { source: SourceError::Checkpoint { source, .. } }) if source.kind() == std::io::ErrorKind::TimedOut)
        );
        assert_eq!(calls.get(), root_scan_calls + 40);
        assert_eq!(effects, 0);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[derive(Debug)]
    struct Line;

    impl TextKind for Line {
        const LABEL: &'static str = "source line";
        const MAX_BYTES: usize = 8;
        const SHAPE: TextShape = TextShape::SingleLine;
    }

    #[test]
    fn bounded_text_model_projects_large_escaped_source_without_owned_text() {
        let text = "é\\\n\t\"value".repeat(50_000);
        let owned = BoundedText::<LargeText>::new(text.clone()).unwrap();
        let expected = crate::encode_record(&owned).unwrap();
        let bytes = serde_json::to_vec(&text).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(&bytes, &memory).unwrap();
        for buffered in [false, true] {
            let mut count = CountSink::default();
            let mut visits = 0;
            let allocation = allocation_counter::measure(|| {
                let mut consume = |value: &dyn precision_wire_model::WireValue| {
                    emit_scoped(value, EmissionMode::Record, &mut count)?;
                    visits += 1;
                    Ok(ControlFlow::Continue(()))
                };
                if buffered {
                    document
                        .with_model::<
                            precision_wire_model::Buffered<BoundedText<LargeText>>,
                            EmissionError,
                        >(&mut consume)
                        .unwrap();
                } else {
                    document
                        .with_model::<BoundedText<LargeText>, EmissionError>(&mut consume)
                        .unwrap();
                }
            });
            assert_eq!(visits, 1);
            assert_eq!(count.count(), expected.len() as u64);
            assert_eq!(allocation.count_total, 0, "buffered source: {buffered}");
            assert_eq!(allocation.bytes_max, 0);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn bounded_text_source_keeps_the_exact_owned_domain_refusal() {
        for text in ["", " ", "ééééé", "a\nb", "a ", " a"] {
            let expected = BoundedText::<Line>::new(text.to_owned()).unwrap_err();
            let bytes = serde_json::to_vec(text).unwrap();
            let bounds = ResourceBounds::default();
            let memory = ScopedMemory::new(&bounds);
            let document = SourceDocument::parse(&bytes, &memory).unwrap();
            let error = document
                .with_model::<BoundedText<Line>, Infallible>(&mut |_| {
                    panic!("a refused text cannot reach its consumer")
                })
                .unwrap_err();
            let ModelSourceError::Domain {
                source: BoundedTextSourceError::Validation(actual),
            } = error
            else {
                panic!("the text keeps its actual domain cause: {error:?}");
            };
            assert_eq!(actual, expected);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn producer_source_keeps_escaped_metadata_borrowed_with_complete_pass_admission() {
        use precision_claims::{Producer, ProducerName, ProducerVersion};
        use precision_resource_bounds::{ResourceBound, ResourceBoundError};

        let producer = Producer::builder()
            .name(ProducerName::new("n".repeat(120)).unwrap())
            .version(ProducerVersion::new("v".repeat(60)).unwrap())
            .build();
        let canonical = crate::encode_record(&producer).unwrap();
        let refused_bounds = ResourceBounds::builder().pass_memory_bytes(64).build();
        let refused_memory = ScopedMemory::new(&refused_bounds);
        let refused_document = SourceDocument::parse(&canonical, &refused_memory).unwrap();
        let refusal = refused_document
            .with_model::<Producer, Infallible>(&mut |_| {
                panic!("an unadmitted producer view cannot reach its consumer")
            })
            .unwrap_err();
        assert!(matches!(
            refusal,
            ModelSourceError::Source {
                source: SourceError::Admission {
                    offset: 0,
                    source: ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit: 64,
                        ..
                    }
                }
            }
        ));
        assert_eq!(refused_memory.retained_bytes(), 0);
        let bytes = format!(
            r#"{{"name":{}"{}","version":"{}"}}"#,
            " ".repeat(32768),
            r"\u006e".repeat(120),
            r"\u0076".repeat(60)
        )
        .into_bytes();
        assert_eq!(
            serde_json::from_slice::<Producer>(&bytes).unwrap(),
            producer
        );
        drop(producer);
        let intermediate_bounds = ResourceBounds::builder().pass_memory_bytes(512).build();
        let intermediate_memory = ScopedMemory::new(&intermediate_bounds);
        let intermediate_document = SourceDocument::parse(&bytes, &intermediate_memory).unwrap();
        let refusal = intermediate_document
            .with_model::<Producer, EmissionError>(&mut |value| {
                emit_scoped(value, EmissionMode::Record, &mut CountSink::default())?;
                Ok(ControlFlow::Continue(()))
            })
            .unwrap_err();
        assert!(matches!(refusal, ModelSourceError::Source {
            source: SourceError::Admission {
                source: ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 512,
                    attempted,
                },
                ..
            }
        } if attempted > 512));
        assert_eq!(intermediate_memory.retained_bytes(), 0);
        let bounds = ResourceBounds::builder().pass_memory_bytes(16384).build();
        assert!(bytes.len() as u64 > bounds.limit(ResourceBound::PassMemory));
        let memory = ScopedMemory::new(&bounds);
        let document = SourceDocument::parse(&bytes, &memory).unwrap();
        for buffered in [false, true] {
            let mut count = CountSink::default();
            let allocation = allocation_counter::measure(|| {
                let mut consume = |value: &dyn precision_wire_model::WireValue| {
                    emit_scoped(value, EmissionMode::Record, &mut count)?;
                    Ok(ControlFlow::Continue(()))
                };
                if buffered {
                    document
                        .with_model::<precision_wire_model::Buffered<Producer>, EmissionError>(
                            &mut consume,
                        )
                        .unwrap();
                } else {
                    document
                        .with_model::<Producer, EmissionError>(&mut consume)
                        .unwrap();
                }
            });
            assert_eq!(count.count(), canonical.len() as u64);
            assert!(
                allocation.bytes_max <= refused_bounds.limit(ResourceBound::PassMemory),
                "owned source storage exceeds its heap ceiling: {} bytes",
                allocation.bytes_max
            );
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}
