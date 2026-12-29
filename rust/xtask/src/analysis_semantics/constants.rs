/// Committed pairing owned by the native fixture suite.
pub(super) const BASELINE_PATH: &str = "rust/crates/precision-operations/tests/operations/cache/native_publication/analysis-semantics-baseline.txt";
/// Exact ignored production-composition oracle.
pub(super) const ORACLE_TEST: &str =
    "cache::native_publication::analysis_semantics_gate::emits_complete_native_semantics_receipt";
/// Version field in the committed pairing.
pub(super) const VERSION_KEY: &str = "analysis-semantics-version";
/// Output identity field in the committed pairing.
pub(super) const DIGEST_KEY: &str = "native-output-digest";
