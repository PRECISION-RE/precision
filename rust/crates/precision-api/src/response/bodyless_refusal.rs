use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Internal pre-run refusal signal shared with the actual HTTP response owner.
#[derive(Clone, Debug, Default)]
pub(crate) struct BodylessRefusal(Arc<AtomicBool>);

impl BodylessRefusal {
    pub(crate) fn require(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub(super) fn required(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
