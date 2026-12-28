use std::cell::Cell;

use precision_wire_model::{ReleaseToken, ScratchAccount, ScratchRefusal};

/// Bounded original scratch account for source-projection fixtures.
#[derive(Debug, bon::Builder)]
#[builder(start_fn(vis = ""), builder_type(vis = ""))]
pub struct SourceScratchAccount {
    limit: u64,
    #[builder(default)]
    retained: Cell<u64>,
    #[builder(default)]
    refusal: Cell<Option<(u64, u64)>>,
}

impl SourceScratchAccount {
    /// Starts one empty account with a byte limit.
    #[must_use]
    pub fn new(limit: u64) -> Self {
        Self::builder().limit(limit).build()
    }

    /// The smallest limit under which `run` meets no refusal, found from the refusals of the account itself.
    ///
    /// `floor` is a limit that `run` needs at least, such as the bytes of a sibling reservation.
    /// `run` lets a refusal end it without a panic.
    #[must_use]
    pub fn smallest_limit(floor: u64, run: impl Fn(&Self)) -> u64 {
        let mut limit = floor;
        loop {
            let account = Self::new(limit);
            run(&account);
            // A refused request exceeds the limit, so each round raises it.
            match account.refusal() {
                Some((retained, requested)) => limit = retained + requested,
                None => return limit,
            }
        }
    }

    /// Bytes held by live grants.
    #[must_use]
    pub fn retained(&self) -> u64 {
        self.retained.get()
    }

    /// Retained and requested bytes of the latest limit refusal.
    #[must_use]
    pub fn refusal(&self) -> Option<(u64, u64)> {
        self.refusal.get()
    }
}

impl ScratchAccount for SourceScratchAccount {
    fn reserve(
        &self,
        count: u64,
        size: u64,
    ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
        let bytes = count.checked_mul(size).ok_or(ScratchRefusal)?;
        let total = self
            .retained
            .get()
            .checked_add(bytes)
            .ok_or(ScratchRefusal)?;
        if total > self.limit {
            self.refusal.set(Some((self.retained.get(), bytes)));
            return Err(ScratchRefusal);
        }
        self.retained.set(total);
        Ok(precision_wire_model::SourceScratchReceipt::raw())
    }

    fn release(&self, _: ReleaseToken, count: u64, size: u64) {
        self.retained.set(self.retained.get() - count * size);
    }

    fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use precision_wire_model::{ScratchAccount, SourceContext};

    use super::SourceScratchAccount;

    #[test]
    fn the_smallest_limit_is_the_peak_of_the_live_grants() {
        let run = |account: &SourceScratchAccount| {
            let context = SourceContext::charged(account);
            let Ok(_sibling) = context.reserve(1, 32) else {
                return;
            };
            drop(context.reserve(1, 100));
            drop(context.reserve(1, 40));
        };
        let limit = SourceScratchAccount::smallest_limit(32, run);
        assert_eq!(limit, 132);

        let short = SourceScratchAccount::new(limit - 1);
        run(&short);
        assert_eq!(short.refusal(), Some((32, 100)));
        assert_eq!(short.retained(), 0);
        assert!(short.reserve(1, limit - 1).is_ok());
    }
}
