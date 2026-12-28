use std::ops::ControlFlow;
use std::sync::Arc;

use precision_pass_host::{Deadline, PassBudget, PassContext, PassStop};
use precision_resource_bounds::{
    BoundDeclarations, BoundRole, LiveMemoryReservation, ResourceBound, RootResourceScope,
    RootResourceScopeError, ScopedMemory,
};

use super::OpenOptions;
use crate::ProjectError;

/// Original resource and clock authority for one project opening.
#[derive(Debug)]
pub struct OpenAuthority {
    context: PassContext,
    _root: Arc<RootResourceScope>,
    _frame: LiveMemoryReservation,
}

impl OpenAuthority {
    /// Preserves a prior projection stop before opening preparation.
    ///
    /// # Errors
    /// The original projection refusal.
    pub fn entry() -> Result<ControlFlow<()>, ProjectError> {
        crate::coordinator::projection_entry::projection_entry()
    }

    /// Starts opening under the supplied policy and clock.
    ///
    /// # Errors
    /// Original projection, deadline or resource authority refusal.
    pub fn new(options: &OpenOptions) -> Result<ControlFlow<(), Self>, ProjectError> {
        if crate::coordinator::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let deadline =
            Deadline::starting_with(options.clock(), options.bounds().pass_time_budget());
        if crate::coordinator::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let reached = deadline.reached();
        if crate::coordinator::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if reached {
            return Err(precision_journal::JournalError::from(
                precision_journal::DerivedError::from(PassStop::DeadlineReached),
            )
            .into());
        }
        let mut declarations = PassBudget::resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        declarations.declare(ResourceBound::ProjectRecordSize, BoundRole::Attestation);
        let bootstrap = size_of::<BoundDeclarations>()
            .checked_add(size_of::<Deadline>())
            .and_then(|bytes| bytes.checked_add(size_of::<PassContext>()))
            .ok_or(RootResourceScopeError::LayoutOverflow)?;
        let built = RootResourceScope::new(
            options.bounds(),
            &declarations,
            size_of::<Self>(),
            bootstrap,
        );
        if crate::coordinator::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let (root, frame, scratch) = built?;
        let context = PassContext::from_root(Arc::clone(&root), deadline);
        let checked = context.checkpoint();
        if crate::coordinator::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked
            .map_err(precision_journal::DerivedError::from)
            .map_err(precision_journal::JournalError::from)?;
        drop(scratch);
        Ok(ControlFlow::Continue(Self {
            context,
            _root: root,
            _frame: frame,
        }))
    }

    /// Creates a scoped view of the original live account.
    #[must_use]
    pub fn memory(&self) -> ScopedMemory<'_, PassContext> {
        ScopedMemory::new(&self.context)
    }

    /// The original execution authority retained through opening.
    #[must_use]
    pub const fn context(&self) -> &PassContext {
        &self.context
    }

    /// Supplies the original typed pass checkpoint for journal opening and recovery.
    #[must_use]
    pub const fn opening_checkpoint(&self) -> precision_journal::OpeningCheckpoint<'_> {
        precision_journal::OpeningCheckpoint::pass(&self.context)
    }

    /// Checks the original deadline and resource authority.
    ///
    /// # Errors
    /// The original pass stop.
    pub fn checkpoint(&self) -> Result<(), precision_journal::JournalError> {
        self.opening_checkpoint().check()
    }

    /// Preserves a pending projection stop while checking the original authority.
    ///
    /// # Errors
    /// The original projection or pass refusal.
    pub fn check(&self) -> Result<ControlFlow<()>, ProjectError> {
        if crate::coordinator::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let checked = self.checkpoint();
        if crate::coordinator::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        Ok(ControlFlow::Continue(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prior_typed_stop_prevents_authority_construction() {
        let options = OpenOptions::builder().build();
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                OpenAuthority::new(&options),
                Ok(ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn memory_views_compete_on_the_same_original_account() {
        use precision_resource_bounds::{ResourceBoundError, ResourceRunError};

        let bounds = precision_resource_bounds::ResourceBounds::builder()
            .pass_memory_bytes(1_048_576)
            .build();
        let options = OpenOptions::builder().bounds(bounds).build();
        let ControlFlow::Continue(authority) = OpenAuthority::new(&options).unwrap() else {
            panic!("unexpected stop");
        };
        let first = authority.memory();
        let second = authority.memory();
        let reservation = first.reserve(614_400).unwrap();
        drop(reservation);
        assert_eq!(first.retained_bytes(), 0);
        let reservation = second.reserve(614_400).unwrap();
        let refusal = first.reserve(614_400).unwrap_err();
        assert!(
            matches!(refusal, ResourceRunError::Resource(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory, limit: 1_048_576, attempted,
        }) if attempted >= 2 * 614_400)
        );
        drop(reservation);
        assert_eq!(second.retained_bytes(), 0);
        assert_eq!(second.reserve(614_400).unwrap_err(), refusal);
    }
}
