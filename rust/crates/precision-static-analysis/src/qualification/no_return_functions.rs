use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_pass_host::{PassContext, PassStop};

use super::NoReturnOrderError;

/// Borrowed effective non-returning addresses used by traversal and qualification.
#[derive(Debug, Clone, Copy)]
pub enum NoReturnFunctions<'a> {
    /// An existing caller's ordered set.
    Set(&'a BTreeSet<VirtualAddress>),
    /// An address sequence checked to be strictly increasing.
    #[non_exhaustive]
    Sorted(&'a [VirtualAddress]),
}

impl<'a> NoReturnFunctions<'a> {
    /// Borrows the admitted ordered address sequence without allocating or copying it.
    ///
    /// # Errors
    ///
    /// Returns the original checkpoint refusal or the first address out of order.
    pub fn from_sorted(
        addresses: &'a [VirtualAddress],
        context: &PassContext,
    ) -> Result<Self, PassStop> {
        context.checkpoint()?;
        for pair in addresses.windows(2) {
            context.checkpoint()?;
            let [previous, address] = pair else { continue };
            if previous >= address {
                return Err(PassStop::failed(NoReturnOrderError {
                    previous: *previous,
                    address: *address,
                }));
            }
        }
        Ok(Self::Sorted(addresses))
    }

    pub(crate) fn contains(self, target: VirtualAddress) -> bool {
        match self {
            Self::Set(addresses) => addresses.contains(&target),
            Self::Sorted(addresses) => addresses.binary_search(&target).is_ok(),
        }
    }
}

impl<'a> From<&'a BTreeSet<VirtualAddress>> for NoReturnFunctions<'a> {
    fn from(addresses: &'a BTreeSet<VirtualAddress>) -> Self {
        Self::Set(addresses)
    }
}
