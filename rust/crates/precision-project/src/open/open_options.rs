use std::sync::Arc;

use bon::Builder;
use precision_attribution::TrackingLevel;
use precision_clock::{Clock, SystemClock};
use precision_resource_bounds::ResourceBounds;
use precision_version_control::CommitIdentity;

use crate::scheduling::CheckpointPolicy;

/// How a project is opened.
///
/// Built with [`OpenOptions::builder`]; every option has a default.
#[derive(Debug, Clone, Builder)]
pub struct OpenOptions {
    /// Whether a directory without a manifest is initialised as a project instead of refused.
    #[builder(default)]
    create: bool,
    /// Identity the checkpoint commits are made under; the repository configuration provides one otherwise.
    identity: Option<CommitIdentity>,
    /// When a checkpoint is made without being asked for.
    #[builder(default)]
    checkpoint_policy: CheckpointPolicy,
    /// Tracking level of the attribution recorded for changes imported from outside the project.
    #[builder(default = TrackingLevel::Complete)]
    tracking_level: TrackingLevel,
    /// The bounds applied to every file the project reads.
    #[builder(default)]
    bounds: ResourceBounds,
    /// The command git runs as the merge driver of the project tree, ensured in the repository at every open.
    merge_driver_command: Option<String>,
    /// The source of time for the idle interval.
    #[builder(default = Arc::new(SystemClock) as Arc<dyn Clock>)]
    clock: Arc<dyn Clock>,
    /// The hook consulted at the cut points from the start of the opening, so a process can be killed in the
    /// recovery or in the import of the tree.
    #[cfg(feature = "fault-injection")]
    cut_hook: Option<Arc<dyn precision_cut_points::CutHook>>,
}

impl OpenOptions {
    pub(crate) fn with_bounds(mut self, bounds: ResourceBounds) -> Self {
        self.bounds = bounds;
        self
    }

    /// Whether a directory without a manifest is initialised as a project.
    #[must_use]
    pub const fn create(&self) -> bool {
        self.create
    }

    /// Identity the checkpoint commits are made under.
    #[must_use]
    pub const fn identity(&self) -> Option<&CommitIdentity> {
        self.identity.as_ref()
    }

    /// When a checkpoint is made without being asked for.
    #[must_use]
    pub const fn checkpoint_policy(&self) -> CheckpointPolicy {
        self.checkpoint_policy
    }

    /// Tracking level of the attribution of imported changes.
    #[must_use]
    pub const fn tracking_level(&self) -> TrackingLevel {
        self.tracking_level
    }

    /// The bounds applied to every file the project reads.
    #[must_use]
    pub const fn bounds(&self) -> &ResourceBounds {
        &self.bounds
    }

    /// The command git runs as the merge driver of the project tree, `None` when the opening does not register one.
    #[must_use]
    pub fn merge_driver_command(&self) -> Option<&str> {
        self.merge_driver_command.as_deref()
    }

    /// The source of time.
    #[must_use]
    pub fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock)
    }

    /// The hook consulted at the cut points from the start of the opening.
    #[cfg(feature = "fault-injection")]
    #[must_use]
    pub fn cut_hook(&self) -> Option<Arc<dyn precision_cut_points::CutHook>> {
        self.cut_hook.as_ref().map(Arc::clone)
    }
}
