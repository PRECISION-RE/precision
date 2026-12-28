use std::error::Error;
use std::ops::ControlFlow;

use crate::ScratchRefusal;
use crate::traversal::root_scope::{Located, record_located};

/// Active fallible callback and the residency of its actual environment.
#[derive(bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(super) struct VisitationConsumer<'callback, Domain: Error + 'static, Grant> {
    pub(super) consumer: &'callback mut dyn FnMut() -> Result<ControlFlow<()>, Domain>,
    #[builder(name = grant)]
    _grant: Grant,
}

impl<'callback, Domain: Error + 'static, Grant> VisitationConsumer<'callback, Domain, Grant> {
    pub(super) fn new(
        consumer: &'callback mut dyn FnMut() -> Result<ControlFlow<()>, Domain>,
        admit: &impl Fn(u64) -> Result<Grant, ScratchRefusal>,
    ) -> Result<Self, Located> {
        let bytes = size_of::<Self>().saturating_add(size_of_val(consumer));
        let grant = admit(u64::try_from(bytes).unwrap_or(u64::MAX))
            .map_err(|source| record_located(source.into()))?;
        Ok(Self::builder().consumer(consumer).grant(grant).build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use crate::{ScratchGrant, SourceContext};
    use std::cell::Cell;
    use std::convert::Infallible;

    #[test]
    fn actual_fallible_callback_environment_has_an_exact_original_boundary() {
        let effects = Cell::new(0);
        let payload = [17; 31];
        let calls = &effects;
        let mut consume = move || {
            assert_eq!(payload[0], 17);
            calls.set(calls.get() + 1);
            Ok::<_, Infallible>(ControlFlow::Continue(()))
        };
        let bytes = (size_of::<VisitationConsumer<'_, Infallible, ScratchGrant<'_>>>()
            + size_of_val(&consume)) as u64;
        for limit in [32 + bytes - 1, 32 + bytes] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let handle = VisitationConsumer::new(&mut consume, &|bytes| context.reserve(1, bytes));
            if limit == 32 + bytes {
                let handle = handle.unwrap();
                assert_eq!(account.retained(), limit);
                assert!((handle.consumer)().unwrap().is_continue());
                assert_eq!(effects.get(), 1);
                assert_eq!(account.retained(), limit);
                drop(handle);
            } else {
                assert!(handle.is_err());
                assert_eq!(effects.get(), 0);
            }
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }
}
