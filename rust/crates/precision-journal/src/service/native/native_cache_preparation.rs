use precision_binary_model::InputIdentity;

/// Actual report-cache preparation before a publication outcome exists.
#[derive(Debug, Clone, Copy)]
pub enum NativeCachePreparation<'a> {
    /// Original completed reuse or uncached outcome.
    Complete(&'a crate::StaticCacheOutcome),
    /// Report bytes prepared for publication under the witness of the inputs they were produced from.
    Publish(InputIdentity),
}
