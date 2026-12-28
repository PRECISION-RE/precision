//! The units of the catalogue's byte accounting: checked addition, the bytes one row adds to the root total, and the
//! rows and bytes one write moves.
//!
//! The root total, the writer's diffs and the integrity scans all count the same unit (key plus value), so the unit
//! has one owner.

use super::DerivedError;

/// Original operands of a refused byte or row count.
pub(crate) struct AccountingOverflow {
    current: u64,
    additional: u64,
}

impl From<AccountingOverflow> for DerivedError {
    fn from(source: AccountingOverflow) -> Self {
        Self::AccountingOverflow {
            current: source.current,
            additional: source.additional,
        }
    }
}

/// Adds two byte or row counts, refusing an overflow instead of wrapping or saturating.
///
/// # Errors
///
/// [`DerivedError::AccountingOverflow`] when the sum does not fit.
pub(crate) fn add(current: u64, additional: u64) -> Result<u64, DerivedError> {
    checked_add(current, additional).map_err(Into::into)
}

/// Retains the exact overflow without constructing a journal refusal during a row visit.
///
/// # Errors
/// The two original operands if their sum cannot be represented.
pub(crate) fn checked_add(current: u64, additional: u64) -> Result<u64, AccountingOverflow> {
    current.checked_add(additional).ok_or(AccountingOverflow {
        current,
        additional,
    })
}

/// Bytes one row adds to the catalogue total: its key and its value.
pub(crate) fn row_bytes(key: &[u8], value: &[u8]) -> u64 {
    row_shape_bytes(key, value.len())
}

/// Bytes one row adds to the catalogue total, from its key and the length of its value.
pub(crate) fn row_shape_bytes(key: &[u8], value_length: usize) -> u64 {
    u64::try_from(key.len().saturating_add(value_length)).unwrap_or(u64::MAX)
}

/// Rows written and deleted by one namespace, with the bytes they add and remove from the catalogue total.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowDiff {
    /// Rows put.
    pub(crate) written: u64,
    /// Rows deleted.
    pub(crate) deleted: u64,
    /// Bytes the written rows add.
    pub(crate) added: u64,
    /// Bytes the deleted and replaced rows remove.
    pub(crate) removed: u64,
}

impl RowDiff {
    /// The sum of two diffs of disjoint rows.
    ///
    /// # Errors
    ///
    /// [`DerivedError::AccountingOverflow`] when a sum does not fit.
    pub(crate) fn combined(self, other: Self) -> Result<Self, DerivedError> {
        Ok(Self {
            written: add(self.written, other.written)?,
            deleted: add(self.deleted, other.deleted)?,
            added: add(self.added, other.added)?,
            removed: add(self.removed, other.removed)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{RowDiff, add, row_bytes, row_shape_bytes};
    use crate::derived::DerivedError;

    #[test]
    fn a_sum_past_the_range_is_refused_and_never_wraps() {
        assert_eq!(add(1, 2).unwrap(), 3);
        assert!(matches!(
            add(u64::MAX, 1),
            Err(DerivedError::AccountingOverflow {
                current: u64::MAX,
                additional: 1
            })
        ));
    }

    #[test]
    fn a_row_counts_its_key_and_its_value() {
        assert_eq!(row_bytes(b"key", b"value"), 8);
        assert_eq!(row_shape_bytes(b"key", 5), 8);
    }

    #[test]
    fn combined_diffs_add_each_field_and_refuse_an_overflow() {
        let first = RowDiff {
            written: 1,
            deleted: 2,
            added: 3,
            removed: 4,
        };
        let second = RowDiff {
            written: 10,
            deleted: 20,
            added: 30,
            removed: 40,
        };
        assert_eq!(
            first.combined(second).unwrap(),
            RowDiff {
                written: 11,
                deleted: 22,
                added: 33,
                removed: 44
            }
        );
        let full = RowDiff {
            written: u64::MAX,
            ..RowDiff::default()
        };
        assert!(first.combined(full).is_err());
    }
}
