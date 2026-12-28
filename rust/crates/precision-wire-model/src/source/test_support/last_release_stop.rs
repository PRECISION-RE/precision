use std::cell::Cell;

use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, TypedFailureCapture};

#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub(crate) struct LastReleaseStop<'scope> {
    capture: &'scope TypedFailureCapture,
    #[builder(default)]
    live: Cell<usize>,
    #[builder(default)]
    armed: Cell<bool>,
    #[builder(default)]
    attempted: Cell<bool>,
}

impl<'scope> LastReleaseStop<'scope> {
    pub(crate) fn new(capture: &'scope TypedFailureCapture) -> Self {
        Self::builder().capture(capture).build()
    }

    pub(crate) fn arm(&self) {
        self.armed.set(true);
    }

    pub(crate) fn attempted(&self) -> bool {
        self.attempted.get()
    }

    pub(crate) fn live(&self) -> usize {
        self.live.get()
    }
}

impl ScratchAccount for LastReleaseStop<'_> {
    fn reserve(&self, _: u64, _: u64) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
        self.live.set(self.live.get() + 1);
        Ok(crate::SourceScratchReceipt::raw())
    }

    fn release(&self, _: ReleaseToken, _: u64, _: u64) {
        let live = self.live.get();
        self.live
            .set(live.checked_sub(1).expect("release without reservation"));
        if live == 1 && self.armed.replace(false) {
            self.attempted.set(true);
            assert_eq!(self.capture.capture(), Ok(true));
        }
    }

    fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
        Ok(())
    }
}
