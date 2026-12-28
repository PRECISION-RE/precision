use std::{any::Any, fmt};

use super::source_scratch::{ReleaseToken, ScratchAccount};

type Backing = triomphe::Arc<dyn Any + Send + Sync>;

enum Retirement {
    Owned(Backing, fn(Backing)),
    Debit {
        backing: Backing,
        bytes: u64,
        retire: fn(&(dyn Any + Send + Sync), u64),
    },
}

/// Exclusive provider-defined retirement of one ordinary scratch reservation.
///
/// An exclusive receipt owns its backing.
/// A debit receipt owns one charge to a shared workspace ledger.
/// A receipt alone does not certify admission by a particular provider.
pub struct SourceScratchReceipt {
    retirement: Option<Retirement>,
}

impl SourceScratchReceipt {
    /// Uses the account's original borrowed release operation.
    #[must_use]
    pub const fn raw() -> Self {
        Self { retirement: None }
    }

    /// Transfers a provider's exclusive owned retirement operation.
    /// The provider retains no aliases to that backing.
    #[must_use]
    pub fn owned(owner: Backing, retire: fn(Backing)) -> Self {
        Self {
            retirement: Some(Retirement::Owned(owner, retire)),
        }
    }

    /// Transfers one already-admitted debit in a shared workspace ledger.
    ///
    /// The receipt owns only the debit. Its backing may serve other independent grants.
    #[must_use]
    pub fn transferred_debit(
        backing: Backing,
        bytes: u64,
        retire: fn(&(dyn Any + Send + Sync), u64),
    ) -> Self {
        Self {
            retirement: Some(Retirement::Debit {
                backing,
                bytes,
                retire,
            }),
        }
    }
}

impl fmt::Debug for SourceScratchReceipt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SourceScratchReceipt")
            .finish_non_exhaustive()
    }
}

impl Drop for SourceScratchReceipt {
    fn drop(&mut self) {
        match self.retirement.take() {
            Some(Retirement::Owned(owner, retire)) => retire(owner),
            Some(Retirement::Debit {
                backing,
                bytes,
                retire,
            }) => retire(backing.as_ref(), bytes),
            None => {}
        }
    }
}

/// Debit retirement in the original borrowed workspace.
pub trait SourceScratchLedger {
    /// Releases one admitted debit.
    fn retire_source_debit(&self, bytes: u64);
}

enum ScopedRetirement<'account> {
    Raw {
        count: u64,
        element_size: u64,
    },
    Account {
        account: &'account dyn ScratchAccount,
        count: u64,
        element_size: u64,
    },
    Owned(Option<Backing>, fn(Backing)),
    Debit {
        backing: Option<Backing>,
        bytes: u64,
        retire: fn(&(dyn Any + Send + Sync), u64),
    },
    Borrowed {
        ledger: &'account dyn SourceScratchLedger,
        bytes: u64,
    },
}

/// Retirement of a scratch charge that may borrow the original workspace.
pub struct ScopedSourceScratchReceipt<'account> {
    retirement: ScopedRetirement<'account>,
}

impl<'account> ScopedSourceScratchReceipt<'account> {
    /// Transfers the debit from a guard that already charged the borrowed ledger.
    #[must_use]
    pub fn borrowed_debit(ledger: &'account dyn SourceScratchLedger, bytes: u64) -> Self {
        Self {
            retirement: ScopedRetirement::Borrowed { ledger, bytes },
        }
    }

    pub(super) fn bind_raw(&mut self, count: u64, element_size: u64) {
        if matches!(self.retirement, ScopedRetirement::Raw { .. }) {
            self.retirement = ScopedRetirement::Raw {
                count,
                element_size,
            };
        }
    }

    pub(super) fn bind_account(
        &mut self,
        account: &'account dyn ScratchAccount,
        count: u64,
        element_size: u64,
    ) {
        if matches!(self.retirement, ScopedRetirement::Raw { .. }) {
            self.retirement = ScopedRetirement::Account {
                account,
                count,
                element_size,
            };
        }
    }

    pub(super) fn raw_debit(&self) -> Option<(u64, u64)> {
        match self.retirement {
            ScopedRetirement::Raw {
                count,
                element_size,
            } => Some((count, element_size)),
            _ => None,
        }
    }
}

impl From<SourceScratchReceipt> for ScopedSourceScratchReceipt<'_> {
    fn from(mut receipt: SourceScratchReceipt) -> Self {
        let retirement = match receipt.retirement.take() {
            None => ScopedRetirement::Raw {
                count: 0,
                element_size: 0,
            },
            Some(Retirement::Owned(owner, retire)) => ScopedRetirement::Owned(Some(owner), retire),
            Some(Retirement::Debit {
                backing,
                bytes,
                retire,
            }) => ScopedRetirement::Debit {
                backing: Some(backing),
                bytes,
                retire,
            },
        };
        Self { retirement }
    }
}

impl fmt::Debug for ScopedSourceScratchReceipt<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ScopedSourceScratchReceipt")
            .finish_non_exhaustive()
    }
}

impl Drop for ScopedSourceScratchReceipt<'_> {
    fn drop(&mut self) {
        match &mut self.retirement {
            ScopedRetirement::Raw { .. } => {}
            ScopedRetirement::Account {
                account,
                count,
                element_size,
            } => {
                account.release(ReleaseToken::new(), *count, *element_size);
            }
            ScopedRetirement::Owned(owner, retire) => {
                if let Some(owner) = owner.take() {
                    retire(owner);
                }
            }
            ScopedRetirement::Debit {
                backing,
                bytes,
                retire,
            } => {
                if let Some(backing) = backing.take() {
                    retire(backing.as_ref(), *bytes);
                }
            }
            ScopedRetirement::Borrowed { ledger, bytes } => ledger.retire_source_debit(*bytes),
        }
    }
}
