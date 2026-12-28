use super::ResourceBoundMetadata;
use crate::{BoundUnit, ResourceBound, constants};

const API_REQUEST_SIZE: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("api-request-size")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_API_REQUEST_SIZE_BYTES)
    .description("received request bodies and decompressed RPC messages")
    .catalog_name("api_request_size_bytes")
    .build();

const API_RESPONSE_SIZE: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("api-response-size")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_API_RESPONSE_SIZE_BYTES)
    .description("sent and received RPC response messages")
    .catalog_name("api_response_size_bytes")
    .build();

const API_DECODE_MEMORY: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("api-decode-memory")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_API_DECODE_MEMORY_BYTES)
    .description("decoded request element allocation overhead")
    .catalog_name("api_decode_memory_bytes")
    .build();

const INPUT_SIZE: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("input-size")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_INPUT_SIZE_BYTES)
    .description("the size of an input file")
    .catalog_name("input_size_bytes")
    .build();

const DECLARED_STRUCTURE_SIZE: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("declared-structure-size")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_DECLARED_STRUCTURE_SIZE_BYTES)
    .description("a size an input announces for one of its parts")
    .catalog_name("declared_structure_size_bytes")
    .build();

const ENTRY_COUNT: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("entry-count")
    .unit(BoundUnit::Entries)
    .default_limit(constants::DEFAULT_ENTRY_COUNT)
    .description("input-table entries, distinct claim dependencies, or one retained namespace's claims and reads")
    .catalog_name("entry_count")
    .build();

const PASS_MEMORY: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("pass-memory")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_PASS_MEMORY_BYTES)
    .description("the memory one analysis pass may hold")
    .catalog_name("pass_memory_bytes")
    .build();

const QUEUE_LENGTH: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("queue-length")
    .unit(BoundUnit::Entries)
    .default_limit(constants::DEFAULT_QUEUE_LENGTH)
    .description("the connections and the jobs queued at once")
    .catalog_name("queue_length")
    .build();

const PASS_TIME_BUDGET: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("pass-time-budget")
    .unit(BoundUnit::Milliseconds)
    .default_limit(constants::DEFAULT_PASS_TIME_BUDGET_MS)
    .description("the time one analysis pass may run")
    .catalog_name("pass_time_budget_ms")
    .build();

const PROJECT_FILE_SIZE: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("project-file-size")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_PROJECT_FILE_SIZE_BYTES)
    .description("the size of one file of the project tree")
    .catalog_name("project_file_size_bytes")
    .build();

const PROJECT_RECORD_SIZE: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("project-record-size")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_PROJECT_RECORD_SIZE_BYTES)
    .description("the size of one record of a project file")
    .catalog_name("project_record_size_bytes")
    .build();

const PROJECT_RECORD_COUNT: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("project-record-count")
    .unit(BoundUnit::Entries)
    .default_limit(constants::DEFAULT_PROJECT_RECORD_COUNT)
    .description("the records of one project file")
    .catalog_name("project_record_count")
    .build();

const DERIVED_CACHE_SIZE: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("derived-cache-size")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_DERIVED_CACHE_SIZE_BYTES)
    .description("the derived catalogue bytes: headers, items, indexes, attestations and control rows, with the reserve set aside for state changes; an optional write that grows them past the larger of this limit and what the catalogue held is declined, and the report pool is judged apart")
    .catalog_name("derived_cache_size_bytes")
    .build();

const DERIVED_CACHE_COUNT: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("derived-cache-count")
    .unit(BoundUnit::Entries)
    .default_limit(constants::DEFAULT_DERIVED_CACHE_COUNT)
    .description("the derived catalogue namespace headers; an optional write that adds one past the larger of this limit and what the catalogue held is declined")
    .catalog_name("derived_cache_count")
    .build();

const RECURSION_DEPTH: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("recursion-depth")
    .unit(BoundUnit::Depth)
    .default_limit(constants::DEFAULT_RECURSION_DEPTH)
    .description("nested levels in one name, type, debug or search pattern traversal")
    .catalog_name("recursion_depth")
    .build();

const DECOMPRESSED_OUTPUT_BYTES: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("decompressed-output")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_DECOMPRESSED_OUTPUT_BYTES)
    .description("expanded bytes of one compressed debug section")
    .catalog_name("decompressed_output_bytes")
    .build();

const DECOMPRESSION_WINDOW_BYTES: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("decompression-window")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_DECOMPRESSION_WINDOW_BYTES)
    .description("the decoder window of one compressed frame")
    .catalog_name("decompression_window_bytes")
    .build();

const NAME_NODES: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("name-nodes")
    .unit(BoundUnit::Entries)
    .default_limit(constants::DEFAULT_NAME_NODES)
    .description("syntax nodes in one decorated name")
    .catalog_name("name_nodes")
    .build();

const RENDERED_NAME_BYTES: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("rendered-name")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_RENDERED_NAME_BYTES)
    .description("emitted bytes of one rendered name")
    .catalog_name("rendered_name_bytes")
    .build();

const EXPRESSION_STEPS: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("expression-steps")
    .unit(BoundUnit::Steps)
    .default_limit(constants::DEFAULT_EXPRESSION_STEPS)
    .description("evaluation operations of one debug expression")
    .catalog_name("expression_steps")
    .build();

const COMPANION_DEPTH: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("companion-depth")
    .unit(BoundUnit::Depth)
    .default_limit(constants::DEFAULT_COMPANION_DEPTH)
    .description("nested references along one companion artifact path")
    .catalog_name("companion_depth")
    .build();

const PAGE_ENTRIES: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("page-entries")
    .unit(BoundUnit::Entries)
    .default_limit(constants::DEFAULT_PAGE_ENTRIES)
    .description("entries one page of a listing returns")
    .catalog_name("page_entries")
    .build();

const QUERY_PATTERN_SIZE: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("query-pattern-size")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_QUERY_PATTERN_SIZE_BYTES)
    .description("the compiled form of one search pattern")
    .catalog_name("query_pattern_size_bytes")
    .build();

const QUERY_PATTERN_CACHE: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("query-pattern-cache")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_QUERY_PATTERN_CACHE_BYTES)
    .description("the matching cache of one search pattern")
    .catalog_name("query_pattern_cache_bytes")
    .build();

const QUERY_REPORTS: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("query-reports")
    .unit(BoundUnit::Entries)
    .default_limit(constants::DEFAULT_QUERY_REPORTS)
    .description("decoded reports kept in memory between queries")
    .catalog_name("query_reports")
    .build();

const QUERY_REPORT_MEMORY: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("query-report-memory")
    .unit(BoundUnit::Bytes)
    .default_limit(constants::DEFAULT_QUERY_REPORT_MEMORY_BYTES)
    .description("memory of the decoded reports kept between queries")
    .catalog_name("query_report_memory_bytes")
    .build();

const FUNCTION_SEARCH: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("function-search")
    .unit(BoundUnit::Steps)
    .default_limit(constants::DEFAULT_FUNCTION_SEARCH_STEPS)
    .description("instructions checked per executable byte when searching for uncalled functions")
    .catalog_name("function_search_steps")
    .build();

const FUNCTION_SEARCH_ROUNDS: ResourceBoundMetadata = ResourceBoundMetadata::builder()
    .name("function-search-rounds")
    .unit(BoundUnit::Steps)
    .default_limit(constants::DEFAULT_FUNCTION_SEARCH_ROUNDS)
    .description("rounds of function discovery over all recovered code")
    .catalog_name("function_search_rounds")
    .build();

impl ResourceBound {
    /// Complete metadata from the resource owner's exhaustive registry.
    #[must_use]
    pub const fn metadata(self) -> ResourceBoundMetadata {
        match self {
            Self::ApiRequestSize => API_REQUEST_SIZE,
            Self::ApiResponseSize => API_RESPONSE_SIZE,
            Self::ApiDecodeMemory => API_DECODE_MEMORY,
            Self::InputSize => INPUT_SIZE,
            Self::DeclaredStructureSize => DECLARED_STRUCTURE_SIZE,
            Self::EntryCount => ENTRY_COUNT,
            Self::PassMemory => PASS_MEMORY,
            Self::QueueLength => QUEUE_LENGTH,
            Self::PassTimeBudget => PASS_TIME_BUDGET,
            Self::ProjectFileSize => PROJECT_FILE_SIZE,
            Self::ProjectRecordSize => PROJECT_RECORD_SIZE,
            Self::ProjectRecordCount => PROJECT_RECORD_COUNT,
            Self::DerivedCacheSize => DERIVED_CACHE_SIZE,
            Self::DerivedCacheCount => DERIVED_CACHE_COUNT,
            Self::RecursionDepth => RECURSION_DEPTH,
            Self::DecompressedOutput => DECOMPRESSED_OUTPUT_BYTES,
            Self::DecompressionWindow => DECOMPRESSION_WINDOW_BYTES,
            Self::NameNodes => NAME_NODES,
            Self::RenderedName => RENDERED_NAME_BYTES,
            Self::ExpressionSteps => EXPRESSION_STEPS,
            Self::CompanionDepth => COMPANION_DEPTH,
            Self::PageEntries => PAGE_ENTRIES,
            Self::QueryPatternSize => QUERY_PATTERN_SIZE,
            Self::QueryPatternCache => QUERY_PATTERN_CACHE,
            Self::QueryReports => QUERY_REPORTS,
            Self::QueryReportMemory => QUERY_REPORT_MEMORY,
            Self::FunctionSearch => FUNCTION_SEARCH,
            Self::FunctionSearchRounds => FUNCTION_SEARCH_ROUNDS,
        }
    }
}
