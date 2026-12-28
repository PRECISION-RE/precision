use std::ops::ControlFlow;

use crate::traversal::root_scope::record_fault;
use crate::{ProjectionError, ScratchRefusal};

/// Active consumer environment and its checked protocol handle.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct RootProtocolConsumer<'callback, Grant> {
    pub(super) consumer: &'callback mut dyn FnMut() -> ControlFlow<()>,
    #[builder(name = grant)]
    _grant: Grant,
}

impl<'callback, Grant> RootProtocolConsumer<'callback, Grant> {
    pub(super) fn new(
        consumer: &'callback mut dyn FnMut() -> ControlFlow<()>,
        admit: &impl Fn(u64) -> Result<Grant, ScratchRefusal>,
    ) -> Result<Self, ProjectionError> {
        let bytes = crate::checked_workspace_size(0, &[size_of::<Self>(), size_of_val(consumer)])
            .map_err(record_fault)?;
        let grant = admit(bytes).map_err(|source| record_fault(source.into()))?;
        Ok(Self::builder().consumer(consumer).grant(grant).build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use crate::{ScratchGrant, SourceContext};
    use std::cell::Cell;

    #[test]
    fn consumer_admits_the_actual_dynamic_environment_and_releases_on_unwind() {
        let calls = Cell::new(0);
        let payload = [17; 127];
        let mut consume = || {
            calls.set(calls.get() + 1);
            assert_eq!(payload[0], 17);
            ControlFlow::Continue(())
        };
        let bytes = (size_of_val(&consume)
            + size_of::<RootProtocolConsumer<'_, ScratchGrant<'_>>>()) as u64;
        let refused = LimitedScratchAccount::new(bytes - 1);
        let context = SourceContext::charged(&refused);
        assert!(
            RootProtocolConsumer::new(&mut consume, &|bytes| context.reserve(1, bytes)).is_err()
        );
        assert_eq!(calls.get(), 0);
        assert_eq!(refused.retained(), 0);
        let account = LimitedScratchAccount::new(bytes);
        let context = SourceContext::charged(&account);
        let consumer =
            RootProtocolConsumer::new(&mut consume, &|bytes| context.reserve(1, bytes)).unwrap();
        assert_eq!(account.retained(), bytes);
        assert!((consumer.consumer)().is_continue());
        assert_eq!(calls.get(), 1);
        assert_eq!(account.retained(), bytes);
        drop(consumer);
        assert_eq!(account.retained(), 0);

        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut consume = || panic!("consumer unwind");
            let consumer =
                RootProtocolConsumer::new(&mut consume, &|bytes| context.reserve(1, bytes))
                    .unwrap();
            let _ = (consumer.consumer)();
        }));
        assert!(panic.is_err());
        assert_eq!(account.retained(), 0);
    }
}
