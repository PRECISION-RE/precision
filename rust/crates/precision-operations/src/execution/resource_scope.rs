use super::Operations;
use precision_pass_host::{Deadline, PassContext};
use precision_resource_bounds::ResourceRunOwner;
use precision_store::Store;
use precision_version_control::VersionControl;

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Creates the original authority for a request and its response.
    /// A nested source stop returns `ControlFlow::Break` before request construction.
    ///
    /// # Errors
    /// Original projection, resource or deadline refusal.
    pub fn request_scope(
        self: &std::sync::Arc<Self>,
    ) -> Result<std::ops::ControlFlow<(), super::RequestScope<S, V>>, crate::OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let deadline =
            Deadline::starting_with(self.project.clock(), self.bounds.pass_time_budget());
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let deadline_reached = deadline.reached();
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        if deadline_reached {
            return Err(crate::NativeProducerError::from(
                precision_pass_host::PassStop::DeadlineReached,
            )
            .into());
        }
        let declarations = crate::native::retention_declarations();
        let scratch = size_of::<precision_resource_bounds::BoundDeclarations>()
            .checked_add(size_of::<Deadline>())
            .and_then(|bytes| bytes.checked_add(size_of::<PassContext>()))
            .ok_or(precision_resource_bounds::RootResourceScopeError::LayoutOverflow)?;
        let (root, frame, scratch_guard) = precision_resource_bounds::RootResourceScope::new(
            &self.bounds,
            &declarations,
            size_of::<super::RequestScope<S, V>>(),
            scratch,
        )?;
        let context = PassContext::from_root(std::sync::Arc::clone(&root), deadline);
        let checkpoint = context.checkpoint();
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        checkpoint.map_err(crate::NativeProducerError::from)?;
        drop(scratch_guard);
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        Ok(std::ops::ControlFlow::Continue(super::RequestScope {
            operations: std::sync::Arc::clone(self),
            context,
            root,
            frame,
        }))
    }

    pub(crate) fn retention_scope(&self) -> (ResourceRunOwner, PassContext) {
        let owner = ResourceRunOwner::builder()
            .bounds(&self.bounds)
            .declarations(&crate::native::retention_declarations())
            .build();
        let context = PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_with(
                self.project.clock(),
                self.bounds.pass_time_budget(),
            ))
            .build();
        (owner, context)
    }
}
