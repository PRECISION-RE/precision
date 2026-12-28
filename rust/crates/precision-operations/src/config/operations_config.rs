use bon::Builder;
use precision_attribution::TrackingLevel;
use precision_resource_bounds::ResourceBounds;

/// How the operations run.
///
/// Built with [`OperationsConfig::builder`]; every option has a default.
#[derive(Debug, Clone, Copy, Builder)]
pub struct OperationsConfig {
    /// How much of the attribution record of a change is kept.
    #[builder(default = TrackingLevel::Complete)]
    tracking_level: TrackingLevel,
    /// Resource policy for canonical queries, transactions, inputs and analysis passes.
    #[builder(default)]
    bounds: ResourceBounds,
    /// Whether the passes start in safe mode: built-in passes only, none run unasked.
    #[builder(default)]
    safe_mode: bool,
}

impl OperationsConfig {
    /// How much of the attribution record of a change is kept.
    #[must_use]
    pub const fn tracking_level(&self) -> TrackingLevel {
        self.tracking_level
    }

    /// The resource bounds.
    #[must_use]
    pub const fn bounds(&self) -> &ResourceBounds {
        &self.bounds
    }

    /// Whether the passes start in safe mode.
    #[must_use]
    pub const fn safe_mode(&self) -> bool {
        self.safe_mode
    }
}
