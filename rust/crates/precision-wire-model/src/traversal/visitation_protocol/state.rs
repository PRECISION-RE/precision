use std::cell::Cell;
use std::error::Error;
use std::ops::ControlFlow;

use super::consumer::VisitationConsumer;
use crate::traversal::root_scope::{RootScope, has_pending_fault, pending_fault, record_fault};
use crate::traversal::typed_failure_scope::{TypedFailureCapture, pending_typed_failure};
use crate::{
    Projection, ProjectionError, ProjectionVisitError, ScopedSourceScratchReceipt, ScratchRefusal,
    SourceContext,
};

fn reserve_event_scratch<'account>(
    context: &SourceContext<'account>,
    bytes: u64,
) -> Option<ScopedSourceScratchReceipt<'account>> {
    let offered = context.reserve_scoped(1, bytes);
    if offered.is_err() {
        record_fault(ProjectionError::from(ScratchRefusal));
    }
    if has_pending_fault() || pending_typed_failure() {
        return None;
    }
    offered.ok()
}

pub(crate) struct VisitationState<'capture, Domain: Error + 'static> {
    failure: Cell<Option<Domain>>,
    capture: &'capture TypedFailureCapture,
    _scope: RootScope,
    stopped: Cell<bool>,
}

impl<'capture, Domain: Error + 'static> VisitationState<'capture, Domain> {
    pub(crate) fn with_capture(capture: &'capture TypedFailureCapture) -> Self {
        Self {
            failure: Cell::new(None),
            capture,
            _scope: RootScope::enter(),
            stopped: Cell::new(false),
        }
    }

    pub(super) fn delivery<'scope, Grant>(
        &'scope self,
        admit: &'scope impl Fn(u64) -> Result<Grant, ScratchRefusal>,
    ) -> impl FnMut(&mut dyn FnMut() -> Result<ControlFlow<()>, Domain>) -> ControlFlow<()> + 'scope
    {
        move |consume| self.deliver_admitted(consume, admit)
    }

    pub(super) fn deliver_admitted<Grant>(
        &self,
        consume: &mut dyn FnMut() -> Result<ControlFlow<()>, Domain>,
        admit: &impl Fn(u64) -> Result<Grant, ScratchRefusal>,
    ) -> ControlFlow<()> {
        let Some(consumer) = self.admit_delivery(consume, admit) else {
            return ControlFlow::Break(());
        };
        let mut outcome = (consumer.consumer)();
        self.complete_delivery(&mut outcome)
    }

    /// Performs the character's original scoped admission before delivery.
    pub(super) fn deliver_prepared_text_callback<Consume>(
        &self,
        context: &crate::SourceContext<'_>,
        consume: Consume,
        nested: bool,
    ) -> ControlFlow<()>
    where
        Consume: FnOnce() -> Result<ControlFlow<()>, Domain>,
    {
        if !self.may_deliver() {
            return ControlFlow::Break(());
        }
        if !nested {
            // The individual-receipt path retains the whole visitation reply.
            let available = Self::text_reply_bytes() - size_of::<Option<()>>();
            let bytes = size_of::<crate::ScratchGrant<'_>>().saturating_sub(available);
            let Ok(_grant) = context.reserve(1, bytes as u64) else {
                record_fault(ProjectionError::from(ScratchRefusal));
                return ControlFlow::Break(());
            };
            if pending_fault().is_some() || pending_typed_failure() {
                self.stopped.set(true);
                return ControlFlow::Break(());
            }
            let mut outcome = consume();
            return self.complete_delivery(&mut outcome);
        }
        let callback = size_of::<Option<(&Self, Consume)>>().saturating_sub(size_of::<Consume>());
        let checking = size_of::<Option<ControlFlow<()>>>()
            + size_of::<Result<ControlFlow<()>, ProjectionError>>();
        let admission = size_of::<Result<(), ScratchRefusal>>();
        let response = size_of::<Option<Result<ControlFlow<()>, ProjectionError>>>()
            .max(checking)
            .saturating_add(admission)
            .max(size_of::<
                Result<ControlFlow<(), ControlFlow<()>>, ProjectionError>,
            >());
        let workspace = match crate::checked_workspace_size(
            0,
            &[
                callback,
                response,
                context.local_scratch_guard_bytes(),
                size_of::<bool>(),
            ],
        ) {
            Ok(bytes) => bytes,
            Err(source) => {
                record_fault(source);
                self.stopped.set(true);
                return ControlFlow::Break(());
            }
        };
        let delivered = context.with_local_scratch(
            workspace,
            move || {
                if pending_fault().is_some() || pending_typed_failure() {
                    self.stopped.set(true);
                    return Ok(ControlFlow::Break(()));
                }
                let mut outcome = consume();
                Ok(self.complete_delivery(&mut outcome))
            },
            std::convert::identity,
        );
        match delivered {
            Ok(ControlFlow::Continue(flow)) => flow,
            Ok(ControlFlow::Break(())) => {
                self.stopped.set(true);
                ControlFlow::Break(())
            }
            Err(source) => {
                record_fault(source);
                self.stopped.set(true);
                ControlFlow::Break(())
            }
        }
    }

    pub(super) fn deliver_event_in<'account>(
        &self,
        visit: impl FnOnce() -> Result<ControlFlow<()>, Domain>,
        context: &crate::SourceContext<'account>,
    ) -> ControlFlow<()> {
        if !self.may_deliver() {
            return ControlFlow::Break(());
        }
        let frame_bytes = crate::checked_workspace_size(
            0,
            &[
                size_of::<Result<ControlFlow<()>, Domain>>(),
                size_of::<crate::ScopedSourceScratchReceipt<'account>>(),
            ],
        );
        // The position dispatcher already admits its receiving reply in
        // visitation_entry_bytes. Its bootstrap reservation has finished
        // before any event, and its final projection reply is still empty.
        // This temporary debit owns only the preparation receipt that
        // remains live while the next receipt enters that existing slot.
        let preparation_bytes = size_of::<ScopedSourceScratchReceipt<'account>>() as u64;
        let frame_bytes = match frame_bytes {
            Ok(bytes) => bytes,
            Err(source) => {
                record_fault(source);
                self.stopped.set(true);
                return ControlFlow::Break(());
            }
        };
        let Some(preparation) = reserve_event_scratch(context, preparation_bytes) else {
            self.stopped.set(true);
            return ControlFlow::Break(());
        };
        let Some(frame) = reserve_event_scratch(context, frame_bytes) else {
            self.stopped.set(true);
            return ControlFlow::Break(());
        };
        drop(preparation);
        if pending_fault().is_some() || pending_typed_failure() {
            self.stopped.set(true);
            return ControlFlow::Break(());
        }
        let mut outcome = visit();
        let flow = self.complete_delivery(&mut outcome);
        drop(frame);
        if pending_fault().is_some() || pending_typed_failure() {
            self.stopped.set(true);
            return ControlFlow::Break(());
        }
        flow
    }

    /// Delivers one element with its callback frame already admitted.
    pub(crate) fn deliver_local(
        &self,
        context: &crate::SourceContext<'_>,
        consumer: impl FnOnce() -> Result<ControlFlow<()>, Domain>,
    ) -> ControlFlow<()> {
        self.deliver_retained(|| match context.require_local_source_checkpoint() {
            Ok(ControlFlow::Continue(())) => consumer(),
            Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
            Err(source) => {
                record_fault(source);
                Ok(ControlFlow::Break(()))
            }
        })
    }

    /// Delivers within a caller-admitted callback frame.
    pub(crate) fn deliver_retained(
        &self,
        consume: impl FnOnce() -> Result<ControlFlow<()>, Domain>,
    ) -> ControlFlow<()> {
        if !self.may_deliver() {
            return ControlFlow::Break(());
        }
        let mut outcome = consume();
        self.complete_delivery(&mut outcome)
    }

    fn admit_delivery<'callback, Grant>(
        &self,
        consume: &'callback mut dyn FnMut() -> Result<ControlFlow<()>, Domain>,
        admit: &impl Fn(u64) -> Result<Grant, ScratchRefusal>,
    ) -> Option<VisitationConsumer<'callback, Domain, Grant>> {
        if !self.may_deliver() {
            return None;
        }
        let consumer = VisitationConsumer::new(consume, admit).ok()?;
        if pending_fault().is_some() || pending_typed_failure() {
            self.stopped.set(true);
            return None;
        }
        Some(consumer)
    }

    fn may_deliver(&self) -> bool {
        let ready = may_visit(self.stopped.get());
        if !ready {
            self.stopped.set(true);
        }
        ready
    }

    fn complete_delivery(&self, outcome: &mut Result<ControlFlow<()>, Domain>) -> ControlFlow<()> {
        let flow = match std::mem::replace(outcome, Ok(ControlFlow::Break(()))) {
            Ok(flow) => flow,
            Err(source) => {
                if self.capture.claim_if_first() {
                    self.failure.set(Some(source));
                }
                ControlFlow::Break(())
            }
        };
        self.stopped.set(flow.is_break());
        if pending_fault().is_some() || pending_typed_failure() {
            ControlFlow::Break(())
        } else {
            flow
        }
    }

    pub(crate) fn finish(
        &self,
        produced: ControlFlow<()>,
    ) -> Result<Projection, ProjectionVisitError<Domain>> {
        if let Some(source) = pending_fault() {
            return Err(ProjectionVisitError::Projection { source });
        }
        if let Some(source) = self.failure.take() {
            return Err(ProjectionVisitError::Visitor { source });
        }
        if pending_typed_failure() {
            return Ok(Projection::Stopped);
        }
        visit_outcome(produced, self.stopped.get())
            .map_err(|source| ProjectionVisitError::Projection { source })
    }

    pub(super) fn text_delivery_bytes() -> usize {
        let failure = size_of::<Cell<Option<Domain>>>();
        let state = size_of::<Self>() - failure;
        // The current callback's cause moves into the previously empty state.
        // Selection needs only its small stop flag, even on an earlier fault.
        let selection = failure.max(size_of::<Result<ControlFlow<()>, Domain>>())
            + size_of::<(ControlFlow<()>, bool)>();
        let checkpoint =
            size_of::<Option<()>>() + size_of::<Result<Option<ControlFlow<()>>, ProjectionError>>();
        state + selection.max(checkpoint)
    }

    pub(super) fn text_reply_bytes() -> usize {
        type Outcome<Domain> = Result<Projection, ProjectionVisitError<Domain>>;
        // The completed visitation moves through the provider's reply slot.
        // Its successful projection can remain live during the final checkpoint.
        let provider_checkpoint = size_of::<Option<Projection>>()
            + size_of::<Result<ControlFlow<()>, ProjectionVisitError<Domain>>>();
        size_of::<Option<Outcome<Domain>>>()
            .max(size_of::<
                Result<ControlFlow<(), Projection>, ProjectionVisitError<Domain>>,
            >())
            .max(size_of::<Outcome<Domain>>())
            .max(provider_checkpoint)
    }
}

pub(super) fn may_visit(stopped: bool) -> bool {
    if pending_fault().is_some() || pending_typed_failure() {
        return false;
    }
    if stopped {
        record_fault(ProjectionError::ContinueAfterStop);
        return false;
    }
    true
}

pub(super) fn visit_outcome(
    produced: ControlFlow<()>,
    stopped: bool,
) -> Result<Projection, ProjectionError> {
    match (produced, stopped) {
        (ControlFlow::Continue(()), false) => Ok(Projection::Completed),
        (ControlFlow::Break(()), true) => Ok(Projection::Stopped),
        (ControlFlow::Continue(()), true) => Err(record_fault(ProjectionError::ContinueAfterStop)),
        (ControlFlow::Break(()), false) => Err(record_fault(ProjectionError::ProducerStopped)),
    }
}
