//! The entry count of a listing page: the requested page size, coerced within the `page-entries` bound.

use connectrpc::ConnectError;
use precision_resource_bounds::{ResourceBound, ResourceBounds};

use crate::ErrorCodes;

/// Entries one page returns when the request states no size, within the page bound.
const DEFAULT_PAGE_ENTRIES: usize = 100;

/// Coercion of a requested page size.
pub(crate) struct PageSize;

impl PageSize {
    /// The entries one page returns for `requested`, coerced down to `page-entries`.
    ///
    /// Zero or a negative size asks for the default size.
    ///
    /// # Errors
    ///
    /// `resource_exhausted` when `page-entries` admits no entry, so no listing could advance.
    pub(crate) fn coerce(requested: i32, bounds: &ResourceBounds) -> Result<usize, ConnectError> {
        bounds
            .check(ResourceBound::PageEntries, 1)
            .map_err(|refused| ErrorCodes::of(refused.into()))?;
        let maximum =
            usize::try_from(bounds.limit(ResourceBound::PageEntries)).unwrap_or(usize::MAX);
        let size = match usize::try_from(requested) {
            Ok(size) if size > 0 => size,
            _ => DEFAULT_PAGE_ENTRIES,
        };
        Ok(size.min(maximum))
    }
}

#[cfg(test)]
mod tests {
    use connectrpc::ErrorCode;

    use super::*;

    fn entries(limit: u64) -> ResourceBounds {
        let mut bounds = ResourceBounds::default();
        bounds.set_limit(ResourceBound::PageEntries, limit);
        bounds
    }

    #[test]
    fn a_bound_of_no_entry_refuses_every_listing() {
        for requested in [0, 1] {
            let refusal = PageSize::coerce(requested, &entries(0)).unwrap_err();
            assert_eq!(refusal.code, ErrorCode::ResourceExhausted);
        }
    }

    #[test]
    fn a_tight_bound_cuts_the_default_and_the_requested_size() {
        for requested in [0, 1, i32::MAX] {
            assert_eq!(PageSize::coerce(requested, &entries(1)).unwrap(), 1);
        }
    }

    #[test]
    fn a_size_at_the_bound_is_kept_and_one_above_it_is_cut() {
        assert_eq!(PageSize::coerce(7, &entries(7)).unwrap(), 7);
        assert_eq!(PageSize::coerce(8, &entries(7)).unwrap(), 7);
    }

    #[test]
    fn the_default_bound_keeps_its_sizes_and_a_lifted_one_admits_more() {
        let bounds = ResourceBounds::default();
        assert_eq!(PageSize::coerce(0, &bounds).unwrap(), 100);
        assert_eq!(PageSize::coerce(-1, &bounds).unwrap(), 100);
        assert_eq!(PageSize::coerce(1001, &bounds).unwrap(), 1000);
        assert_eq!(PageSize::coerce(5000, &entries(5000)).unwrap(), 5000);
    }
}
