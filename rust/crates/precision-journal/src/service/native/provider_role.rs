/// Semantic provider role contributing to native analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderRole {
    /// Loader retained with the actual image.
    LoadOrigin,
    /// Decoder executing recursive instruction recovery.
    PrimaryDecoder,
    /// Optional metadata implementation used by recovery.
    Metadata,
    /// Native analysis, mapping, admission and report codec implementation.
    NativeAnalysis,
}
