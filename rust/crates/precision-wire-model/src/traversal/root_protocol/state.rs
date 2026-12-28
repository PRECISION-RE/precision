use std::cell::Cell;
use std::ops::ControlFlow;

use super::consumer::RootProtocolConsumer;
use crate::traversal::root_scope::{
    Located, RootFault, RootScope, has_pending_fault, record_fault,
};
use crate::traversal::typed_failure_scope::pending_typed_failure;
use crate::{Projection, ProjectionError, ScratchRefusal};

pub(crate) struct RootProtocolState {
    _scope: RootScope,
    delivery: Cell<RootDeliveryState>,
}

#[derive(Clone, Copy)]
enum RootDeliveryState {
    Pending,
    Delivered,
    Stopped,
}

impl RootProtocolState {
    pub(super) fn new() -> Self {
        Self {
            _scope: RootScope::enter(),
            delivery: Cell::new(RootDeliveryState::Pending),
        }
    }

    pub(super) fn delivery<'scope, Grant>(
        &'scope self,
        admit: &'scope impl Fn(u64) -> Result<Grant, ScratchRefusal>,
    ) -> impl FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()> + 'scope {
        move |consume| {
            let Some(consumer) = self.admit_delivery(consume, admit) else {
                return ControlFlow::Break(());
            };
            let outcome = (consumer.consumer)();
            self.complete_delivery(outcome)
        }
    }

    pub(super) fn admitted_delivery(
        &self,
    ) -> impl FnMut(&mut dyn FnMut() -> ControlFlow<()>) -> ControlFlow<()> + '_ {
        move |consume| self.deliver_admitted(consume)
    }

    pub(crate) fn deliver_admitted(
        &self,
        consume: impl FnOnce() -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        if !self.begin_delivery() {
            return ControlFlow::Break(());
        }
        self.complete_delivery(consume())
    }

    fn admit_delivery<'callback, Grant>(
        &self,
        consume: &'callback mut dyn FnMut() -> ControlFlow<()>,
        admit: &impl Fn(u64) -> Result<Grant, ScratchRefusal>,
    ) -> Option<RootProtocolConsumer<'callback, Grant>> {
        if !self.begin_delivery() {
            return None;
        }
        let consumer = RootProtocolConsumer::new(consume, admit).ok()?;
        if has_pending_fault() || pending_typed_failure() {
            return None;
        }
        Some(consumer)
    }

    fn begin_delivery(&self) -> bool {
        if has_pending_fault() || pending_typed_failure() {
            return false;
        }
        let fault = match self.delivery.get() {
            RootDeliveryState::Pending => {
                self.delivery.set(RootDeliveryState::Delivered);
                return true;
            }
            RootDeliveryState::Delivered => ProjectionError::RepeatedRoot,
            RootDeliveryState::Stopped => ProjectionError::ContinueAfterStop,
        };
        record_fault(fault);
        false
    }

    fn complete_delivery(&self, outcome: ControlFlow<()>) -> ControlFlow<()> {
        if outcome.is_break() {
            self.delivery.set(RootDeliveryState::Stopped);
        }
        if has_pending_fault() || pending_typed_failure() {
            ControlFlow::Break(())
        } else {
            outcome
        }
    }

    pub(super) fn finish<E>(
        &self,
        produced: Result<ControlFlow<()>, E>,
    ) -> Result<Result<Projection, E>, Located> {
        self.finish_with_fault(produced)
    }

    pub(super) fn finish_with_fault<E, Fault: RootFault>(
        &self,
        produced: Result<ControlFlow<()>, E>,
    ) -> Result<Result<Projection, E>, Fault> {
        if let Some(source) = Fault::pending() {
            return Err(source);
        }
        if pending_typed_failure() {
            return Ok(Ok(Projection::Stopped));
        }
        let produced = match produced {
            Ok(flow) => flow,
            Err(error) => return Ok(Err(error)),
        };
        let outcome = match (produced, self.delivery.get()) {
            (ControlFlow::Continue(()), RootDeliveryState::Delivered) => Ok(Projection::Completed),
            (ControlFlow::Continue(()), RootDeliveryState::Pending) => {
                Err(ProjectionError::ZeroRoot)
            }
            (ControlFlow::Break(()), RootDeliveryState::Stopped) => Ok(Projection::Stopped),
            (ControlFlow::Continue(()), RootDeliveryState::Stopped) => {
                Err(ProjectionError::ContinueAfterStop)
            }
            (ControlFlow::Break(()), RootDeliveryState::Pending | RootDeliveryState::Delivered) => {
                Err(ProjectionError::ProducerStopped)
            }
        };
        outcome.map(Ok).map_err(Fault::record)
    }
}
