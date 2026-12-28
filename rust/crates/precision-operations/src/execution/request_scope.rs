use std::fmt;
use std::sync::Arc;

use precision_pass_host::PassContext;
use precision_resource_bounds::RootResourceScope;
use precision_store::Store;
use precision_version_control::VersionControl;

use super::Operations;

/// Original resource authority retained for one operation request.
pub struct RequestScope<S: Store, V: VersionControl> {
    pub(super) operations: Arc<Operations<S, V>>,
    pub(super) context: PassContext,
    pub(super) root: Arc<RootResourceScope>,
    pub(super) frame: precision_resource_bounds::LiveMemoryReservation,
}

impl<S: Store, V: VersionControl> fmt::Debug for RequestScope<S, V> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RequestScope")
            .finish_non_exhaustive()
    }
}

impl<S: Store, V: VersionControl> RequestScope<S, V> {
    /// Shares this exact request authority with its original live frame admission.
    ///
    /// # Errors
    /// Original projection, deadline, layout or memory refusal.
    ///
    /// # Panics
    /// Never: the allocation just made has one owner.
    #[expect(clippy::expect_used, reason = "the allocation just made has one owner")]
    pub fn share(mut self) -> Result<std::ops::ControlFlow<(), Arc<Self>>, crate::OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let checkpoint = self.context.checkpoint();
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        checkpoint.map_err(crate::NativeProducerError::from)?;
        let allocation = precision_resource_bounds::arc_allocation_requested_bytes::<Self>()
            .and_then(|bytes| u64::try_from(bytes).ok())
            .ok_or(precision_resource_bounds::RootResourceScopeError::LayoutOverflow)?;
        let growth = self.frame.grow(allocation);
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        growth.map_err(crate::OperationError::from)?;
        let mut shared = Arc::new(self);
        let frame = &mut Arc::get_mut(&mut shared)
            .expect("new shared scope is unique")
            .frame;
        let requested = u64::try_from(size_of::<Self>())
            .map_err(|_| precision_resource_bounds::RootResourceScopeError::LayoutOverflow)?;
        if !frame.try_shrink(requested)? {
            return Err(
                precision_resource_bounds::RootResourceScopeError::FrameReleaseExceedsReservation {
                    requested,
                }
                .into(),
            );
        }
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        Ok(std::ops::ControlFlow::Continue(shared))
    }

    /// The operations instance that created this request.
    #[must_use]
    pub fn operations(&self) -> &Operations<S, V> {
        &self.operations
    }

    /// The original checked request context.
    #[must_use]
    pub const fn context(&self) -> &PassContext {
        &self.context
    }
}
