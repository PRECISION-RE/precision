use thiserror::Error;

/// Why the selection does not admit a run of a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PassRefusal {
    /// The pass is in the disabled set, for example because it was running when the process last died.
    #[error("the pass is disabled")]
    Disabled,
    /// Safe mode admits built-in passes only.
    #[error("safe mode admits built-in passes only")]
    ExtensionInSafeMode,
    /// Safe mode starts no automatic analysis.
    #[error("safe mode starts no automatic analysis")]
    AutomaticInSafeMode,
}
