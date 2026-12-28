//! Exercise admission and custody of an owned source allocation through a real document occurrence.

use std::{cell::Cell, ops::ControlFlow};

use precision_project_format::SourceDocument;
use precision_resource_bounds::{ResourceBounds, ScopedMemory};
use precision_wire_model::{
    Projection, ReleaseToken, ScratchAccount, ScratchRefusal, SourceConstruction, SourceContext,
    SourceNode, SourceScratchReceipt, with_constructed_model_value,
};

#[derive(Debug)]
pub(super) struct OneShotCapacity {
    request: (u64, u64),
    deny: bool,
    pub(super) attempts: Cell<u32>,
    pub(super) capacity_live: Cell<bool>,
    pub(super) total: Cell<u64>,
}

impl OneShotCapacity {
    pub(super) fn new(request: (u64, u64), deny: bool) -> Self {
        Self {
            request,
            deny,
            attempts: Cell::new(0),
            capacity_live: Cell::new(false),
            total: Cell::new(0),
        }
    }
}

impl ScratchAccount for OneShotCapacity {
    fn reserve(&self, count: u64, size: u64) -> Result<SourceScratchReceipt, ScratchRefusal> {
        let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
        let total = self.total.get().checked_add(bytes).ok_or(ScratchRefusal)?;
        if (count, size) == self.request {
            let first = self.attempts.replace(self.attempts.get() + 1) == 0;
            if self.deny || !first {
                return Err(ScratchRefusal);
            }
            assert!(!self.capacity_live.replace(true));
        }
        self.total.set(total);
        Ok(SourceScratchReceipt::raw())
    }

    fn release(&self, _: ReleaseToken, count: u64, size: u64) {
        if (count, size) == self.request {
            assert!(self.capacity_live.replace(false));
        }
        self.total.set(self.total.get() - count * size);
    }

    fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
        Ok(())
    }
}

pub(super) fn check_owned_capacity<T: SourceConstruction>(text: &str, request: (u64, u64))
where
    T::Value: serde::de::DeserializeOwned + std::fmt::Debug + PartialEq,
{
    let input = format!(r#"{{"value":{text}}}"#);
    let expected: T::Value = serde_json::from_str(text).unwrap();
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let document = SourceDocument::parse(input.as_bytes(), &memory).unwrap();
    for deny in [false, true] {
        let account = OneShotCapacity::new(request, deny);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 31).unwrap();
        assert_eq!(
            document
                .project(&mut |_, node| {
                    let SourceNode::Object(object) = node else {
                        panic!("expected value wrapper");
                    };
                    object.visit_member_occurrences(&mut |_, occurrence| {
                        let outcome = with_constructed_model_value::<T, _, _>(
                            &context,
                            &occurrence,
                            |value| {
                                assert!(!deny);
                                assert_eq!(value, &expected);
                                assert!(account.capacity_live.get());
                                assert_eq!(account.attempts.get(), 1);
                                assert!(account.total.get() >= 31 + request.0 * request.1);
                            },
                        );
                        if deny {
                            let source = outcome
                                .expect_err("the only admission for the backing was refused");
                            let mut cause: Option<&(dyn std::error::Error + 'static)> =
                                Some(&source);
                            let mut scratch = false;
                            while let Some(error) = cause {
                                scratch |= error.is::<ScratchRefusal>();
                                cause = error.source();
                            }
                            assert!(scratch, "original raw refusal must survive: {source:?}");
                        } else {
                            assert_eq!(outcome.unwrap(), ControlFlow::Continue(()));
                        }
                        ControlFlow::Continue(())
                    })
                })
                .unwrap(),
            Projection::Completed
        );
        assert_eq!(account.attempts.get(), 1);
        assert!(!account.capacity_live.get());
        assert_eq!(account.total.get(), 31);
        assert_eq!(memory.retained_bytes(), 0);
        drop(sibling);
        assert_eq!(account.total.get(), 0);
    }
}
