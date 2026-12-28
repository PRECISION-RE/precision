use std::alloc::Layout;
use std::cell::RefCell;
use std::ops::ControlFlow;
use std::sync::atomic::AtomicUsize;

use triomphe::UniqueArc;

use crate::{ProjectionError, ScratchGrant, ScratchRefusal, SourceContext};

/// Failure to receive an original allocation's capacity at a construction destination.
#[derive(Debug, thiserror::Error)]
pub enum ConstructionCapacityError {
    /// The receiving allocation cannot be represented by the original account.
    #[error("source construction capacity custody layout is too large")]
    Layout,
    /// The original account refused storage for a further capacity grant.
    #[error("source construction capacity custody was refused")]
    Scratch(#[source] ScratchRefusal),
    /// The fallible allocator refused the admitted receiving storage.
    #[error("source construction capacity custody allocation failed")]
    Allocation(#[source] triomphe::AllocError),
    /// The original construction checkpoint refused the transfer.
    #[error("source construction capacity transfer stopped")]
    Projection(#[source] ProjectionError),
    /// The allocation grant belongs to another live account.
    #[error("source construction capacity belongs to a different account")]
    ForeignAccount,
}

struct CapacityNode<'account> {
    backing: Option<ScratchGrant<'account>>,
    residency: Option<ScratchGrant<'account>>,
    previous: Option<UniqueArc<CapacityNode<'account>>>,
}

#[derive(Default)]
struct CapacityStack<'account> {
    first: Option<ScratchGrant<'account>>,
    head: Option<UniqueArc<CapacityNode<'account>>>,
    length: usize,
}

#[derive(Default)]
pub(super) struct ConstructionCapacity<'account> {
    stack: RefCell<CapacityStack<'account>>,
}

impl<'account> ConstructionCapacity<'account> {
    pub(super) fn mark(&self) -> usize {
        self.stack.borrow().length
    }

    pub(super) fn retain<E, Report>(
        &self,
        context: &SourceContext<'account>,
        backing: &mut Option<ScratchGrant<'account>>,
        report: Report,
    ) -> Result<ControlFlow<()>, E>
    where
        Report: FnOnce(ConstructionCapacityError) -> Result<ControlFlow<()>, E>,
    {
        let Some(original) = backing.as_ref() else {
            return Ok(ControlFlow::Continue(()));
        };
        match context.checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => return report(ConstructionCapacityError::Projection(source)),
        }
        if !context.owns_grant(original) {
            return report(ConstructionCapacityError::ForeignAccount);
        }
        let length = self.mark();
        let Some(next_length) = length.checked_add(1) else {
            return report(ConstructionCapacityError::Layout);
        };
        if length == 0 {
            let mut stack = self.stack.borrow_mut();
            stack.first = backing.take();
            stack.length = next_length;
            return Ok(ControlFlow::Continue(()));
        }
        let preparation = crate::checked_workspace_size(
            0,
            &[
                size_of::<Report>(),
                size_of::<usize>(),
                size_of::<Option<u64>>(),
                size_of::<Result<Layout, std::alloc::LayoutError>>(),
                size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
                size_of::<ScratchGrant<'_>>(),
                size_of::<CapacityNode<'_>>(),
                size_of::<Result<UniqueArc<CapacityNode<'_>>, triomphe::AllocError>>(),
                size_of::<Result<ControlFlow<()>, E>>(),
            ],
        );
        let preparation = match preparation {
            Ok(preparation) => preparation,
            Err(source) => return report(ConstructionCapacityError::Projection(source)),
        };
        let _preparation = match context.reserve(1, preparation) {
            Ok(preparation) => preparation,
            Err(source) => return report(ConstructionCapacityError::Scratch(source)),
        };
        match context.checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => return report(ConstructionCapacityError::Projection(source)),
        }
        let layout = Layout::new::<AtomicUsize>()
            .extend(Layout::new::<CapacityNode<'_>>())
            .ok()
            .and_then(|(allocation, _)| u64::try_from(allocation.pad_to_align().size()).ok());
        let Some(bytes) = layout else {
            return report(ConstructionCapacityError::Layout);
        };
        let residency = match context.reserve(1, bytes) {
            Ok(residency) => residency,
            Err(source) => return report(ConstructionCapacityError::Scratch(source)),
        };
        match context.checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => return report(ConstructionCapacityError::Projection(source)),
        }
        let mut node = match UniqueArc::try_new(CapacityNode {
            backing: None,
            residency: None,
            previous: None,
        }) {
            Ok(node) => node,
            Err(source) => return report(ConstructionCapacityError::Allocation(source)),
        };
        let mut stack = self.stack.borrow_mut();
        let Some(next_length) = stack.length.checked_add(1) else {
            drop(stack);
            return report(ConstructionCapacityError::Layout);
        };
        node.backing = backing.take();
        node.residency = Some(residency);
        node.previous = stack.head.take();
        stack.head = Some(node);
        stack.length = next_length;
        Ok(ControlFlow::Continue(()))
    }

    pub(super) fn retire_after(&self, mark: usize) {
        loop {
            let (backing, residency) = {
                let mut stack = self.stack.borrow_mut();
                if stack.length <= mark {
                    return;
                }
                stack.length -= 1;
                match stack.head.take() {
                    Some(node) => {
                        let CapacityNode {
                            backing,
                            residency,
                            previous,
                        } = UniqueArc::into_inner(node);
                        stack.head = previous;
                        (backing, residency)
                    }
                    None => (stack.first.take(), None),
                }
            };
            drop(backing);
            drop(residency);
        }
    }
}

impl Drop for ConstructionCapacity<'_> {
    fn drop(&mut self) {
        self.retire_after(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;

    #[test]
    fn rejects_a_live_capacity_from_another_account_before_taking_it() {
        let original = LimitedScratchAccount::new(32);
        let foreign = LimitedScratchAccount::new(32);
        let context = SourceContext::charged(&original);
        let other = SourceContext::charged(&foreign);
        let destination = ConstructionCapacity::default();
        let sibling = context.reserve(1, 3).unwrap();
        let mut backing = Some(other.reserve(4, 2).unwrap());

        assert!(matches!(
            destination.retain(&context, &mut backing, Err),
            Err(ConstructionCapacityError::ForeignAccount)
        ));
        assert_eq!(destination.mark(), 0);
        assert_eq!(original.retained(), 3);
        assert_eq!(foreign.retained(), 8);
        drop(backing);
        assert_eq!(original.retained(), 3);
        assert_eq!(foreign.retained(), 0);
        drop(sibling);
        assert_eq!(original.retained(), 0);
    }
}
