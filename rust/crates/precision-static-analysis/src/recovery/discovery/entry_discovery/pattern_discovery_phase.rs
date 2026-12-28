/// Byte-pattern admission relative to ordinary and metadata-derived root decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::recovery) enum PatternDiscoveryPhase {
    /// Ordinary roots must finish before scanning executable bytes.
    Unscanned,
    /// Typed frames and scope roots precede the remaining byte patterns.
    ScopeRoots,
    /// Every remaining byte pattern is on the original frontier.
    Released,
}
