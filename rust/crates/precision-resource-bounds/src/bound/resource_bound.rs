use std::fmt;

use super::bound_unit::BoundUnit;
use super::error::ResourceBoundError;

/// One named resource bound.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    strum::EnumIter,
    strum::EnumCount,
    strum::VariantArray,
)]
pub enum ResourceBound {
    /// Received request body and decompressed RPC message size.
    ApiRequestSize,
    /// Sent and received RPC response message size.
    ApiResponseSize,
    /// Decoded request element allocation overhead.
    ApiDecodeMemory,
    /// Size of an input file.
    InputSize,
    /// Size announced by a field read from an input, checked before any allocation.
    DeclaredStructureSize,
    /// Entries in an announced input table or distinct dependency slots in one claim.
    EntryCount,
    /// Memory one pass may hold.
    PassMemory,
    /// Length of a work queue.
    QueueLength,
    /// Time one pass may run.
    PassTimeBudget,
    /// Size of one file of the project tree, the manifest included.
    ProjectFileSize,
    /// Size of one record of a project file.
    ProjectRecordSize,
    /// Number of records in one project file.
    ProjectRecordCount,
    /// Cumulative derived-cache keys, generations and analyzer payload bytes.
    DerivedCacheSize,
    /// Live derived-result namespaces in the cache.
    DerivedCacheCount,
    /// Nested levels in one name, type or debug-information traversal.
    RecursionDepth,
    /// Expanded bytes of one compressed debug section.
    DecompressedOutput,
    /// Decoder window size of one compressed frame, in bytes.
    DecompressionWindow,
    /// Syntax nodes admitted for one decorated name.
    NameNodes,
    /// Bytes emitted for one rendered name.
    RenderedName,
    /// Evaluation operations of one debug expression.
    ExpressionSteps,
    /// Nested references along one companion-artifact path.
    CompanionDepth,
    /// Entries one page of a listing returns.
    PageEntries,
    /// Compiled size of one search pattern.
    QueryPatternSize,
    /// Matching cache of one search pattern.
    QueryPatternCache,
    /// Decoded reports kept in memory between queries.
    QueryReports,
    /// Memory of the decoded reports kept between queries.
    QueryReportMemory,
    /// Instructions examined per executable byte when checking possible function starts.
    FunctionSearch,
    /// Rounds of function discovery over the recovered code.
    FunctionSearchRounds,
}

impl ResourceBound {
    /// All registered bounds, in registry order.
    pub const ALL: &'static [Self] = <Self as strum::VariantArray>::VARIANTS;

    /// Checks usage against an explicit capacity for this named resource.
    ///
    /// # Errors
    /// Usage above the capacity retains the exact resource, capacity and attempted value.
    pub const fn check(self, limit: u64, attempted: u64) -> Result<(), ResourceBoundError> {
        if attempted > limit {
            return Err(ResourceBoundError::LimitReached {
                bound: self,
                limit,
                attempted,
            });
        }
        Ok(())
    }

    /// Checked cumulative usage under an explicit capacity.
    ///
    /// # Errors
    /// Arithmetic overflow or usage exceeding the capacity, with original numeric operands.
    pub fn checked_total(
        self,
        limit: u64,
        current: u64,
        additional: u64,
    ) -> Result<u64, ResourceBoundError> {
        let total =
            current
                .checked_add(additional)
                .ok_or(ResourceBoundError::AccountingOverflow {
                    bound: self,
                    current,
                    additional,
                })?;
        self.check(limit, total)?;
        Ok(total)
    }

    /// Kebab-case name of the bound, stable across releases.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.metadata().name()
    }

    /// Unit of the bound's limit and of the values checked against it.
    #[must_use]
    pub const fn unit(self) -> BoundUnit {
        self.metadata().unit()
    }
}

impl fmt::Display for ResourceBound {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use strum::{EnumCount as _, IntoEnumIterator as _};

    use super::{BoundUnit, ResourceBound};

    #[test]
    fn every_explicit_capacity_preserves_exact_usage_and_overflow_causes() {
        for bound in ResourceBound::iter() {
            assert_eq!(bound.check(7, 7), Ok(()));
            assert_eq!(
                bound.check(7, 8),
                Err(super::ResourceBoundError::LimitReached {
                    bound,
                    limit: 7,
                    attempted: 8
                })
            );
            assert_eq!(bound.checked_total(7, 3, 4), Ok(7));
            assert_eq!(
                bound.checked_total(7, 7, 1),
                Err(super::ResourceBoundError::LimitReached {
                    bound,
                    limit: 7,
                    attempted: 8
                })
            );
            assert_eq!(
                bound.checked_total(u64::MAX, u64::MAX, 1),
                Err(super::ResourceBoundError::AccountingOverflow {
                    bound,
                    current: u64::MAX,
                    additional: 1
                })
            );
        }
    }

    #[test]
    fn names_are_unique_across_bounds() {
        let names: HashSet<_> = ResourceBound::iter().map(ResourceBound::name).collect();
        assert_eq!(names.len(), ResourceBound::COUNT);
    }

    #[test]
    fn units_follow_what_each_bound_measures() {
        assert_eq!(ResourceBound::ApiRequestSize.unit(), BoundUnit::Bytes);
        assert_eq!(ResourceBound::ApiDecodeMemory.unit(), BoundUnit::Bytes);
        assert_eq!(ResourceBound::InputSize.unit(), BoundUnit::Bytes);
        assert_eq!(
            ResourceBound::DeclaredStructureSize.unit(),
            BoundUnit::Bytes
        );
        assert_eq!(ResourceBound::PassMemory.unit(), BoundUnit::Bytes);
        assert_eq!(ResourceBound::ProjectFileSize.unit(), BoundUnit::Bytes);
        assert_eq!(ResourceBound::ProjectRecordSize.unit(), BoundUnit::Bytes);
        assert_eq!(ResourceBound::ProjectRecordCount.unit(), BoundUnit::Entries);
        assert_eq!(ResourceBound::EntryCount.unit(), BoundUnit::Entries);
        assert_eq!(ResourceBound::QueueLength.unit(), BoundUnit::Entries);
        assert_eq!(
            ResourceBound::PassTimeBudget.unit(),
            BoundUnit::Milliseconds
        );
    }
}
