use std::cell::Cell;

use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, TypedFailureCapture};

#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(crate) struct GrantCountStop<'scope> {
    capture: &'scope TypedFailureCapture,
    target: usize,
    #[builder(default)]
    live: Cell<usize>,
    #[builder(default)]
    attempted: Cell<bool>,
}

impl<'scope> GrantCountStop<'scope> {
    pub(crate) fn new(capture: &'scope TypedFailureCapture, target: usize) -> Self {
        Self::builder().capture(capture).target(target).build()
    }

    pub(crate) fn attempted(&self) -> bool {
        self.attempted.get()
    }

    pub(crate) fn live(&self) -> usize {
        self.live.get()
    }
}

impl ScratchAccount for GrantCountStop<'_> {
    fn reserve(&self, _: u64, _: u64) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
        self.live.set(self.live.get() + 1);
        Ok(crate::SourceScratchReceipt::raw())
    }

    fn release(&self, _: ReleaseToken, _: u64, _: u64) {
        let live = self.live.get();
        self.live
            .set(live.checked_sub(1).expect("release without reservation"));
        if live == self.target && !self.attempted.replace(true) {
            assert_eq!(self.capture.capture(), Ok(true));
        }
    }

    fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
        Ok(())
    }
}
