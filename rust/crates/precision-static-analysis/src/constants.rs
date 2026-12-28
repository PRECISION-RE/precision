/// Built-in producer and pass identity of recursive analysis.
pub const RECURSIVE_ANALYSIS_PASS_NAME: &str = "recursive-static-analysis";

/// Analyzer implementation version supplied by the workspace.
pub const ANALYZER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default minimum number of characters in a referenced string candidate.
pub const DEFAULT_MINIMUM_STRING_CHARACTERS: u32 = 4;
