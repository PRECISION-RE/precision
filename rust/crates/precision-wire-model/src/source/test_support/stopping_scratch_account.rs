use std::cell::Cell;

use crate::{ReleaseToken, ScratchAccount, ScratchRefusal, TypedFailureCapture};

#[derive(Debug)]
pub(crate) struct StoppingScratchAccount<'scope> {
    capture: &'scope TypedFailureCapture,
    retained: Cell<u64>,
    remaining: Cell<Option<usize>>,
    refused: bool,
}

impl<'scope> StoppingScratchAccount<'scope> {
    pub(crate) fn new(capture: &'scope TypedFailureCapture, refused: bool) -> Self {
        Self {
            capture,
            retained: Cell::new(0),
            remaining: Cell::new(None),
            refused,
        }
    }

    pub(crate) fn arm(&self) {
        self.arm_after(0);
    }

    pub(crate) fn arm_after(&self, reservations: usize) {
        self.remaining.set(Some(reservations));
    }

    pub(crate) fn retained(&self) -> u64 {
        self.retained.get()
    }
}

impl ScratchAccount for StoppingScratchAccount<'_> {
    fn reserve(
        &self,
        count: u64,
        size: u64,
    ) -> Result<crate::SourceScratchReceipt, ScratchRefusal> {
        if self.remaining.get() == Some(0) {
            self.remaining.set(None);
            assert_eq!(self.capture.capture(), Ok(true));
            if self.refused {
                return Err(ScratchRefusal);
            }
        } else if let Some(remaining) = self.remaining.get() {
            self.remaining.set(Some(remaining - 1));
        }
        let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
        self.retained.set(
            self.retained
                .get()
                .checked_add(bytes)
                .ok_or(ScratchRefusal)?,
        );
        Ok(crate::SourceScratchReceipt::raw())
    }

    fn release(&self, _: ReleaseToken, count: u64, size: u64) {
        self.retained.set(self.retained.get() - count * size);
    }

    fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
        Ok(())
    }
}
