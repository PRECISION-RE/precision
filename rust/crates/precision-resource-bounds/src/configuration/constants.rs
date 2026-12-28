//! Unit factors and default limit of every resource bound.

/// Bytes in one kibibyte.
pub const BYTES_PER_KIBIBYTE: u64 = 1024;

/// Bytes in one mebibyte.
pub const BYTES_PER_MEBIBYTE: u64 = 1024 * BYTES_PER_KIBIBYTE;

/// Bytes in one gibibyte.
pub const BYTES_PER_GIBIBYTE: u64 = 1024 * BYTES_PER_MEBIBYTE;

/// Milliseconds in one second.
pub const MILLISECONDS_PER_SECOND: u64 = 1000;

/// Seconds in one minute.
pub const SECONDS_PER_MINUTE: u64 = 60;

/// Default received request body and decompressed message budget, in bytes.
pub const DEFAULT_API_REQUEST_SIZE_BYTES: u64 = 4 * BYTES_PER_MEBIBYTE;

/// Default sent and received response message budget, in bytes.
///
/// The next power of two above the largest observed unary native-analysis body, 110867885 bytes.
pub const DEFAULT_API_RESPONSE_SIZE_BYTES: u64 = 128 * BYTES_PER_MEBIBYTE;

/// Default decoded request element allocation budget, in bytes.
pub const DEFAULT_API_DECODE_MEMORY_BYTES: u64 = 32 * BYTES_PER_MEBIBYTE;

/// Default limit on the size of an input file, in bytes.
pub const DEFAULT_INPUT_SIZE_BYTES: u64 = BYTES_PER_GIBIBYTE;

/// Default limit on a size announced by an input field, in bytes.
pub const DEFAULT_DECLARED_STRUCTURE_SIZE_BYTES: u64 = 256 * BYTES_PER_MEBIBYTE;

/// Default limit on the entries an input table announces (2^24).
pub const DEFAULT_ENTRY_COUNT: u64 = 16_777_216;

/// Default limit on the memory one pass may hold, in bytes.
pub const DEFAULT_PASS_MEMORY_BYTES: u64 = 4 * BYTES_PER_GIBIBYTE;

/// Default limit on the length of a work queue (2^16).
pub const DEFAULT_QUEUE_LENGTH: u64 = 65_536;

/// Default limit on the time one pass may run, in milliseconds (ten minutes).
pub const DEFAULT_PASS_TIME_BUDGET_MS: u64 = 10 * SECONDS_PER_MINUTE * MILLISECONDS_PER_SECOND;

/// Default limit on the size of one file of the project tree, in bytes.
pub const DEFAULT_PROJECT_FILE_SIZE_BYTES: u64 = 64 * BYTES_PER_MEBIBYTE;

/// Default limit on the size of one record of a project file, in bytes.
///
/// A comment holds up to 64 KiB of text, which JSON may spell with up to six bytes per character.
pub const DEFAULT_PROJECT_RECORD_SIZE_BYTES: u64 = BYTES_PER_MEBIBYTE;

/// Default limit on the records of one project file (2^16).
pub const DEFAULT_PROJECT_RECORD_COUNT: u64 = 65_536;

/// Default cumulative derived-cache key, generation and payload budget, in bytes.
pub const DEFAULT_DERIVED_CACHE_SIZE_BYTES: u64 = 256 * BYTES_PER_MEBIBYTE;

/// Default number of live derived-result namespaces.
pub const DEFAULT_DERIVED_CACHE_COUNT: u64 = 65_536;

/// Default active traversal depth for a name, type or debug tree.
pub const DEFAULT_RECURSION_DEPTH: u64 = 256;

/// Default expanded size of one compressed debug section, in bytes.
pub const DEFAULT_DECOMPRESSED_OUTPUT_BYTES: u64 = 512 * BYTES_PER_MEBIBYTE;

/// Default decompressor frame window, in bytes.
pub const DEFAULT_DECOMPRESSION_WINDOW_BYTES: u64 = 128 * BYTES_PER_MEBIBYTE;

/// Default syntax-node count for one decorated name.
pub const DEFAULT_NAME_NODES: u64 = 1_048_576;

/// Default rendered size of one name, in bytes.
pub const DEFAULT_RENDERED_NAME_BYTES: u64 = BYTES_PER_MEBIBYTE;

/// Default evaluation-operation count for one debug expression.
pub const DEFAULT_EXPRESSION_STEPS: u64 = 1_048_576;

/// Default depth of one companion-artifact reference chain.
pub const DEFAULT_COMPANION_DEPTH: u64 = 64;

/// Default largest number of entries one listing page returns.
pub const DEFAULT_PAGE_ENTRIES: u64 = 1000;

/// Default compiled size of one search pattern, in bytes: 1 MiB.
pub const DEFAULT_QUERY_PATTERN_SIZE_BYTES: u64 = 1024 * 1024;

/// Default matching cache of one search pattern, in bytes: 2 MiB.
pub const DEFAULT_QUERY_PATTERN_CACHE_BYTES: u64 = 2 * 1024 * 1024;

/// Default number of decoded reports kept between queries.
pub const DEFAULT_QUERY_REPORTS: u64 = 4;

/// Default memory of the decoded reports kept between queries, in bytes: 512 MiB.
pub const DEFAULT_QUERY_REPORT_MEMORY_BYTES: u64 = 512 * 1024 * 1024;

/// Instructions the search for uncalled functions may read for each executable byte.
/// The allowance is shared across all addresses and all discovery rounds.
pub const DEFAULT_FUNCTION_SEARCH_STEPS: u64 = 16;

/// Function discovery rounds over all recovered code.
/// A chain of references can reveal just one more entry per round.
pub const DEFAULT_FUNCTION_SEARCH_ROUNDS: u64 = 512;
