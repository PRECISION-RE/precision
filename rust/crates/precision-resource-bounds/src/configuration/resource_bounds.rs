use std::time::Duration;

use bon::Builder;

use crate::bound::{ResourceBound, ResourceBoundError};
use crate::configuration::ResponseSizeAdvisory;

/// Limit of every resource bound; each value is configurable and defaults to its constant.
///
/// Persistence carries declared identity limits or consumed run evidence.
///
/// ```compile_fail
/// let configured = precision_resource_bounds::ResourceBounds::default();
/// let _ = serde_json::to_string(&configured);
/// ```
///
/// ```compile_fail
/// let _ = serde_json::from_str::<precision_resource_bounds::ResourceBounds>("{}");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Builder)]
pub struct ResourceBounds {
    #[builder(default = ResourceBound::ApiRequestSize.metadata().default_limit())]
    api_request_size_bytes: u64,
    #[builder(default = ResourceBound::ApiResponseSize.metadata().default_limit())]
    api_response_size_bytes: u64,
    #[builder(default = ResourceBound::ApiDecodeMemory.metadata().default_limit())]
    api_decode_memory_bytes: u64,
    #[builder(default = ResourceBound::InputSize.metadata().default_limit())]
    input_size_bytes: u64,
    #[builder(default = ResourceBound::DeclaredStructureSize.metadata().default_limit())]
    declared_structure_size_bytes: u64,
    #[builder(default = ResourceBound::EntryCount.metadata().default_limit())]
    entry_count: u64,
    #[builder(default = ResourceBound::PassMemory.metadata().default_limit())]
    pass_memory_bytes: u64,
    #[builder(default = ResourceBound::QueueLength.metadata().default_limit())]
    queue_length: u64,
    #[builder(default = ResourceBound::PassTimeBudget.metadata().default_limit())]
    pass_time_budget_ms: u64,
    #[builder(default = ResourceBound::ProjectFileSize.metadata().default_limit())]
    project_file_size_bytes: u64,
    #[builder(default = ResourceBound::ProjectRecordSize.metadata().default_limit())]
    project_record_size_bytes: u64,
    #[builder(default = ResourceBound::ProjectRecordCount.metadata().default_limit())]
    project_record_count: u64,
    #[builder(default = ResourceBound::DerivedCacheSize.metadata().default_limit())]
    derived_cache_size_bytes: u64,
    #[builder(default = ResourceBound::DerivedCacheCount.metadata().default_limit())]
    derived_cache_count: u64,
    #[builder(default = ResourceBound::RecursionDepth.metadata().default_limit())]
    recursion_depth: u64,
    #[builder(default = ResourceBound::DecompressedOutput.metadata().default_limit())]
    decompressed_output_bytes: u64,
    #[builder(default = ResourceBound::DecompressionWindow.metadata().default_limit())]
    decompression_window_bytes: u64,
    #[builder(default = ResourceBound::NameNodes.metadata().default_limit())]
    name_nodes: u64,
    #[builder(default = ResourceBound::RenderedName.metadata().default_limit())]
    rendered_name_bytes: u64,
    #[builder(default = ResourceBound::ExpressionSteps.metadata().default_limit())]
    expression_steps: u64,
    #[builder(default = ResourceBound::CompanionDepth.metadata().default_limit())]
    companion_depth: u64,
    #[builder(default = ResourceBound::PageEntries.metadata().default_limit())]
    page_entries: u64,
    #[builder(default = ResourceBound::QueryPatternSize.metadata().default_limit())]
    query_pattern_size_bytes: u64,
    #[builder(default = ResourceBound::QueryPatternCache.metadata().default_limit())]
    query_pattern_cache_bytes: u64,
    #[builder(default = ResourceBound::QueryReports.metadata().default_limit())]
    query_reports: u64,
    #[builder(default = ResourceBound::QueryReportMemory.metadata().default_limit())]
    query_report_memory_bytes: u64,
    #[builder(default = ResourceBound::FunctionSearch.metadata().default_limit())]
    function_search_steps: u64,
    #[builder(default = ResourceBound::FunctionSearchRounds.metadata().default_limit())]
    function_search_rounds: u64,
}

impl Default for ResourceBounds {
    fn default() -> Self {
        Self::builder().build()
    }
}

impl ResourceBounds {
    /// Assigns one configured capacity without changing any other resource.
    pub const fn set_limit(&mut self, bound: ResourceBound, limit: u64) {
        match bound {
            ResourceBound::ApiRequestSize => self.api_request_size_bytes = limit,
            ResourceBound::ApiResponseSize => self.api_response_size_bytes = limit,
            ResourceBound::ApiDecodeMemory => self.api_decode_memory_bytes = limit,
            ResourceBound::InputSize => self.input_size_bytes = limit,
            ResourceBound::DeclaredStructureSize => self.declared_structure_size_bytes = limit,
            ResourceBound::EntryCount => self.entry_count = limit,
            ResourceBound::PassMemory => self.pass_memory_bytes = limit,
            ResourceBound::QueueLength => self.queue_length = limit,
            ResourceBound::PassTimeBudget => self.pass_time_budget_ms = limit,
            ResourceBound::ProjectFileSize => self.project_file_size_bytes = limit,
            ResourceBound::ProjectRecordSize => self.project_record_size_bytes = limit,
            ResourceBound::ProjectRecordCount => self.project_record_count = limit,
            ResourceBound::DerivedCacheSize => self.derived_cache_size_bytes = limit,
            ResourceBound::DerivedCacheCount => self.derived_cache_count = limit,
            ResourceBound::RecursionDepth => self.recursion_depth = limit,
            ResourceBound::DecompressedOutput => self.decompressed_output_bytes = limit,
            ResourceBound::DecompressionWindow => self.decompression_window_bytes = limit,
            ResourceBound::NameNodes => self.name_nodes = limit,
            ResourceBound::RenderedName => self.rendered_name_bytes = limit,
            ResourceBound::ExpressionSteps => self.expression_steps = limit,
            ResourceBound::CompanionDepth => self.companion_depth = limit,
            ResourceBound::PageEntries => self.page_entries = limit,
            ResourceBound::QueryPatternSize => self.query_pattern_size_bytes = limit,
            ResourceBound::QueryPatternCache => self.query_pattern_cache_bytes = limit,
            ResourceBound::QueryReports => self.query_reports = limit,
            ResourceBound::QueryReportMemory => self.query_report_memory_bytes = limit,
            ResourceBound::FunctionSearch => self.function_search_steps = limit,
            ResourceBound::FunctionSearchRounds => self.function_search_rounds = limit,
        }
    }

    /// Limit of `bound`, in the unit of `bound`.
    #[must_use]
    pub const fn limit(&self, bound: ResourceBound) -> u64 {
        match bound {
            ResourceBound::ApiRequestSize => self.api_request_size_bytes,
            ResourceBound::ApiResponseSize => self.api_response_size_bytes,
            ResourceBound::ApiDecodeMemory => self.api_decode_memory_bytes,
            ResourceBound::InputSize => self.input_size_bytes,
            ResourceBound::DeclaredStructureSize => self.declared_structure_size_bytes,
            ResourceBound::EntryCount => self.entry_count,
            ResourceBound::PassMemory => self.pass_memory_bytes,
            ResourceBound::QueueLength => self.queue_length,
            ResourceBound::PassTimeBudget => self.pass_time_budget_ms,
            ResourceBound::ProjectFileSize => self.project_file_size_bytes,
            ResourceBound::ProjectRecordSize => self.project_record_size_bytes,
            ResourceBound::ProjectRecordCount => self.project_record_count,
            ResourceBound::DerivedCacheSize => self.derived_cache_size_bytes,
            ResourceBound::DerivedCacheCount => self.derived_cache_count,
            ResourceBound::RecursionDepth => self.recursion_depth,
            ResourceBound::DecompressedOutput => self.decompressed_output_bytes,
            ResourceBound::DecompressionWindow => self.decompression_window_bytes,
            ResourceBound::NameNodes => self.name_nodes,
            ResourceBound::RenderedName => self.rendered_name_bytes,
            ResourceBound::ExpressionSteps => self.expression_steps,
            ResourceBound::CompanionDepth => self.companion_depth,
            ResourceBound::PageEntries => self.page_entries,
            ResourceBound::QueryPatternSize => self.query_pattern_size_bytes,
            ResourceBound::QueryPatternCache => self.query_pattern_cache_bytes,
            ResourceBound::QueryReports => self.query_reports,
            ResourceBound::QueryReportMemory => self.query_report_memory_bytes,
            ResourceBound::FunctionSearch => self.function_search_steps,
            ResourceBound::FunctionSearchRounds => self.function_search_rounds,
        }
    }

    /// Time one pass may run.
    #[must_use]
    pub const fn pass_time_budget(&self) -> Duration {
        Duration::from_millis(self.pass_time_budget_ms)
    }

    /// Accepts `attempted` when it does not exceed the limit of `bound`.
    ///
    /// # Errors
    ///
    /// [`ResourceBoundError::LimitReached`] when `attempted` is above the limit, naming `bound`.
    pub const fn check(
        &self,
        bound: ResourceBound,
        attempted: u64,
    ) -> Result<(), ResourceBoundError> {
        bound.check(self.limit(bound), attempted)
    }

    /// Advice on the api-response-size limit against pass memory and the request limit; empty when neither applies.
    ///
    /// The limits are never refused for these relations: each advice is a warning for the operator.
    #[must_use]
    pub fn response_size_advisories(&self) -> Vec<ResponseSizeAdvisory> {
        let response_size = self.limit(ResourceBound::ApiResponseSize);
        let pass_memory = self.limit(ResourceBound::PassMemory);
        let request_size = self.limit(ResourceBound::ApiRequestSize);
        let mut advisories = Vec::new();
        if response_size > pass_memory {
            advisories.push(ResponseSizeAdvisory::AbovePassMemory {
                response_size,
                pass_memory,
            });
        }
        if response_size < request_size {
            advisories.push(ResponseSizeAdvisory::BelowRequestSize {
                response_size,
                request_size,
            });
        }
        advisories
    }

    /// Adds resource usage without saturating into an admissible maximum.
    ///
    /// # Errors
    ///
    /// Arithmetic overflow or a total exceeding the configured resource bound.
    pub fn checked_total(
        &self,
        bound: ResourceBound,
        current: u64,
        additional: u64,
    ) -> Result<u64, ResourceBoundError> {
        bound.checked_total(self.limit(bound), current, additional)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;
    use strum::IntoEnumIterator as _;

    use super::ResourceBounds;
    use crate::bound::{ResourceBound, ResourceBoundError};
    use crate::configuration::constants;

    const TEST_LIMIT: u64 = 7;

    #[test]
    fn keyed_updates_match_each_named_builder_for_the_full_capacity_range() {
        for bound in ResourceBound::iter() {
            for value in [0, TEST_LIMIT, u64::MAX] {
                let mut actual = ResourceBounds::default();
                actual.set_limit(bound, value);
                assert_eq!(actual, bounds_with_only(bound, value), "{bound}={value}");
            }
        }
    }

    #[test]
    fn checked_resource_totals_admit_exact_limits_and_reject_overflow() {
        let bounds = ResourceBounds::builder().entry_count(TEST_LIMIT).build();
        assert_eq!(
            bounds.checked_total(ResourceBound::EntryCount, TEST_LIMIT - 1, 1),
            Ok(TEST_LIMIT)
        );
        assert!(matches!(
            bounds.checked_total(ResourceBound::EntryCount, TEST_LIMIT, 1),
            Err(ResourceBoundError::LimitReached { .. })
        ));
        let bounds = ResourceBounds::builder().entry_count(u64::MAX).build();
        assert!(matches!(
            bounds.checked_total(ResourceBound::EntryCount, u64::MAX, 1),
            Err(ResourceBoundError::AccountingOverflow {
                bound: ResourceBound::EntryCount,
                current: u64::MAX,
                additional: 1
            })
        ));
    }

    fn bounds_with_only(bound: ResourceBound, limit: u64) -> ResourceBounds {
        let defaults = ResourceBounds::builder();
        match bound {
            ResourceBound::ApiRequestSize => defaults.api_request_size_bytes(limit).build(),
            ResourceBound::ApiResponseSize => defaults.api_response_size_bytes(limit).build(),
            ResourceBound::ApiDecodeMemory => defaults.api_decode_memory_bytes(limit).build(),
            ResourceBound::InputSize => defaults.input_size_bytes(limit).build(),
            ResourceBound::DeclaredStructureSize => {
                defaults.declared_structure_size_bytes(limit).build()
            }
            ResourceBound::EntryCount => defaults.entry_count(limit).build(),
            ResourceBound::PassMemory => defaults.pass_memory_bytes(limit).build(),
            ResourceBound::QueueLength => defaults.queue_length(limit).build(),
            ResourceBound::PassTimeBudget => defaults.pass_time_budget_ms(limit).build(),
            ResourceBound::ProjectFileSize => defaults.project_file_size_bytes(limit).build(),
            ResourceBound::ProjectRecordSize => defaults.project_record_size_bytes(limit).build(),
            ResourceBound::ProjectRecordCount => defaults.project_record_count(limit).build(),
            ResourceBound::DerivedCacheSize => defaults.derived_cache_size_bytes(limit).build(),
            ResourceBound::DerivedCacheCount => defaults.derived_cache_count(limit).build(),
            ResourceBound::RecursionDepth => defaults.recursion_depth(limit).build(),
            ResourceBound::DecompressedOutput => defaults.decompressed_output_bytes(limit).build(),
            ResourceBound::DecompressionWindow => {
                defaults.decompression_window_bytes(limit).build()
            }
            ResourceBound::NameNodes => defaults.name_nodes(limit).build(),
            ResourceBound::RenderedName => defaults.rendered_name_bytes(limit).build(),
            ResourceBound::ExpressionSteps => defaults.expression_steps(limit).build(),
            ResourceBound::CompanionDepth => defaults.companion_depth(limit).build(),
            ResourceBound::PageEntries => defaults.page_entries(limit).build(),
            ResourceBound::QueryPatternSize => defaults.query_pattern_size_bytes(limit).build(),
            ResourceBound::QueryPatternCache => defaults.query_pattern_cache_bytes(limit).build(),
            ResourceBound::QueryReports => defaults.query_reports(limit).build(),
            ResourceBound::QueryReportMemory => defaults.query_report_memory_bytes(limit).build(),
            ResourceBound::FunctionSearch => defaults.function_search_steps(limit).build(),
            ResourceBound::FunctionSearchRounds => defaults.function_search_rounds(limit).build(),
        }
    }

    #[test]
    fn native_response_default_admits_the_measured_unary_body_without_changing_request_decode() {
        let bounds = ResourceBounds::default();
        assert_eq!(bounds.limit(ResourceBound::ApiResponseSize), 134_217_728);
        assert_eq!(bounds.limit(ResourceBound::ApiDecodeMemory), 33_554_432);
        assert!(
            bounds
                .check(ResourceBound::ApiResponseSize, 110_867_885)
                .is_ok()
        );
    }

    #[test]
    fn every_default_is_the_value_of_its_constant() {
        let bounds = ResourceBounds::default();
        assert_eq!(
            bounds.limit(ResourceBound::ApiRequestSize),
            constants::DEFAULT_API_REQUEST_SIZE_BYTES
        );
        assert_eq!(
            bounds.limit(ResourceBound::ApiResponseSize),
            constants::DEFAULT_API_RESPONSE_SIZE_BYTES
        );
        assert_eq!(
            bounds.limit(ResourceBound::ApiDecodeMemory),
            constants::DEFAULT_API_DECODE_MEMORY_BYTES
        );
        assert_eq!(
            bounds.limit(ResourceBound::InputSize),
            constants::DEFAULT_INPUT_SIZE_BYTES
        );
        assert_eq!(
            bounds.limit(ResourceBound::DeclaredStructureSize),
            constants::DEFAULT_DECLARED_STRUCTURE_SIZE_BYTES
        );
        assert_eq!(
            bounds.limit(ResourceBound::EntryCount),
            constants::DEFAULT_ENTRY_COUNT
        );
        assert_eq!(
            bounds.limit(ResourceBound::PassMemory),
            constants::DEFAULT_PASS_MEMORY_BYTES
        );
        assert_eq!(
            bounds.limit(ResourceBound::QueueLength),
            constants::DEFAULT_QUEUE_LENGTH
        );
        assert_eq!(
            bounds.limit(ResourceBound::PassTimeBudget),
            constants::DEFAULT_PASS_TIME_BUDGET_MS
        );
        assert_eq!(
            bounds.limit(ResourceBound::ProjectFileSize),
            constants::DEFAULT_PROJECT_FILE_SIZE_BYTES
        );
        assert_eq!(
            bounds.limit(ResourceBound::ProjectRecordSize),
            constants::DEFAULT_PROJECT_RECORD_SIZE_BYTES
        );
        assert_eq!(
            bounds.limit(ResourceBound::ProjectRecordCount),
            constants::DEFAULT_PROJECT_RECORD_COUNT
        );
        assert_eq!(
            bounds.limit(ResourceBound::DerivedCacheSize),
            constants::DEFAULT_DERIVED_CACHE_SIZE_BYTES
        );
        assert_eq!(
            bounds.limit(ResourceBound::DerivedCacheCount),
            constants::DEFAULT_DERIVED_CACHE_COUNT
        );
    }

    #[test]
    fn a_value_equal_to_the_limit_is_within_the_bound() {
        for bound in ResourceBound::iter() {
            let bounds = bounds_with_only(bound, TEST_LIMIT);
            assert_eq!(bounds.check(bound, TEST_LIMIT), Ok(()), "{bound}");
        }
    }

    #[test]
    fn a_value_above_the_limit_returns_the_error_naming_that_bound() {
        for bound in ResourceBound::iter() {
            let bounds = bounds_with_only(bound, TEST_LIMIT);
            assert_eq!(
                bounds.check(bound, TEST_LIMIT + 1),
                Err(ResourceBoundError::LimitReached {
                    bound,
                    limit: TEST_LIMIT,
                    attempted: TEST_LIMIT + 1,
                }),
                "{bound}"
            );
        }
    }

    #[test]
    fn lowering_one_bound_leaves_every_other_bound_unchanged() {
        let defaults = ResourceBounds::default();
        for lowered in ResourceBound::iter() {
            let bounds = bounds_with_only(lowered, TEST_LIMIT);
            for other in ResourceBound::iter().filter(|other| *other != lowered) {
                assert_eq!(
                    bounds.limit(other),
                    defaults.limit(other),
                    "{lowered} then {other}"
                );
            }
        }
    }

    #[test]
    fn a_zero_limit_refuses_any_positive_value() {
        let bounds = bounds_with_only(ResourceBound::QueueLength, 0);
        assert_eq!(bounds.check(ResourceBound::QueueLength, 0), Ok(()));
        assert!(bounds.check(ResourceBound::QueueLength, 1).is_err());
    }

    #[test]
    fn the_pass_time_budget_is_its_millisecond_limit_as_a_duration() {
        let bounds = bounds_with_only(ResourceBound::PassTimeBudget, 1500);
        assert_eq!(bounds.pass_time_budget(), Duration::from_millis(1500));
    }
}
