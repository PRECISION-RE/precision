use std::any::Any;
use std::fmt;
use std::ops::ControlFlow;
use std::sync::Arc;

use connectrpc::Dispatcher;
use precision_operations::{OperationError, Operations};
use precision_store::Store;
use precision_version_control::VersionControl;

use crate::request_authority_error::RequestAuthorityError;

pub(crate) trait RequestResources: Send + Sync {
    fn context(&self) -> &precision_pass_host::PassContext;
    fn bounds(&self) -> &precision_resource_bounds::ResourceBounds;
}

impl<S, V> RequestResources for precision_operations::RequestScope<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    fn context(&self) -> &precision_pass_host::PassContext {
        precision_operations::RequestScope::context(self)
    }

    fn bounds(&self) -> &precision_resource_bounds::ResourceBounds {
        self.operations().bounds()
    }
}

#[derive(Clone)]
pub(crate) struct PreparedRequestScope {
    state: Arc<crate::request_response_state::RequestResponseState>,
}

impl PreparedRequestScope {
    pub(crate) fn owner(&self) -> Arc<dyn Any + Send + Sync> {
        self.state.clone()
    }

    pub(crate) fn response(&self) -> Arc<crate::request_response_state::RequestResponseState> {
        Arc::clone(&self.state)
    }
}

pub(crate) struct PreparedRequestTarget {
    target: Arc<RequestTarget>,
    scope: Option<PreparedRequestScope>,
}

impl PreparedRequestTarget {
    pub(crate) fn begin(
        target: Arc<RequestTarget>,
    ) -> Result<ControlFlow<(), Self>, RequestAuthorityError> {
        let ControlFlow::Continue(scope) = target.begin()? else {
            return Ok(ControlFlow::Break(()));
        };
        Ok(ControlFlow::Continue(Self { target, scope }))
    }

    pub(crate) fn dispatcher(&self) -> Arc<dyn Dispatcher> {
        self.target.dispatcher()
    }

    pub(crate) fn bounds(&self) -> &precision_resource_bounds::ResourceBounds {
        self.target.bounds()
    }

    pub(crate) fn scope(&self) -> Option<&PreparedRequestScope> {
        self.scope.as_ref()
    }
}

trait RequestAuthority: Send + Sync {
    fn begin(&self) -> Result<ControlFlow<(), PreparedRequestScope>, RequestAuthorityError>;
}

impl<S, V> RequestAuthority for Arc<Operations<S, V>>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    fn begin(&self) -> Result<ControlFlow<(), PreparedRequestScope>, RequestAuthorityError> {
        let ControlFlow::Continue(scope) = self.request_scope()? else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(scope) = scope.share()? else {
            return Ok(ControlFlow::Break(()));
        };
        // TODO: Admit the complete bootstrap and overlapping request control frames.
        let allocation = precision_resource_bounds::arc_allocation_requested_bytes::<
            crate::request_response_state::RequestResponseState,
        >()
        .and_then(|bytes| {
            bytes.checked_add(size_of::<crate::request_response_state::RequestResponseState>())
        })
        .and_then(|bytes| u64::try_from(bytes).ok())
        .ok_or(precision_resource_bounds::RootResourceScopeError::LayoutOverflow)
        .map_err(OperationError::from)?;
        let mut storage = None;
        let admitted = scope.context().admit_composite_live_memory(
            scope.context().resources(),
            None,
            &mut storage,
            allocation,
        );
        if precision_wire_model::projection_checkpoint()
            .map_err(precision_journal::DerivedError::from)
            .map_err(precision_journal::JournalError::from)
            .map_err(OperationError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(RequestAuthorityError::StorageAdmission)?;
        let checkpoint = scope.context().checkpoint();
        if precision_wire_model::projection_checkpoint()
            .map_err(precision_journal::DerivedError::from)
            .map_err(precision_journal::JournalError::from)
            .map_err(OperationError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checkpoint
            .map_err(precision_operations::NativeProducerError::from)
            .map_err(OperationError::from)?;
        let owner: Arc<dyn Any + Send + Sync> = scope.clone();
        let resources: Arc<dyn RequestResources> = scope;
        let mut state = Arc::new(crate::request_response_state::RequestResponseState {
            owner,
            resources,
            response_offer: crate::request_response_offer::RequestResponseOffer::default(),
            terminal_output: std::sync::Mutex::new(None),
            terminal_diagnostic: std::sync::OnceLock::new(),
            storage: storage.ok_or(RequestAuthorityError::MissingRegistration)?,
        });
        let released = Arc::get_mut(&mut state)
            .ok_or(RequestAuthorityError::StateAlreadyShared)?
            .storage
            .try_shrink(size_of::<crate::request_response_state::RequestResponseState>() as u64);
        if precision_wire_model::projection_checkpoint()
            .map_err(precision_journal::DerivedError::from)
            .map_err(precision_journal::JournalError::from)
            .map_err(OperationError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if !released.map_err(RequestAuthorityError::StorageRelease)? {
            return Err(RequestAuthorityError::ConstructionFrameTooSmall);
        }
        let checkpoint = state.resources.context().checkpoint();
        if precision_wire_model::projection_checkpoint()
            .map_err(precision_journal::DerivedError::from)
            .map_err(precision_journal::JournalError::from)
            .map_err(OperationError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        checkpoint
            .map_err(precision_operations::NativeProducerError::from)
            .map_err(OperationError::from)?;
        Ok(ControlFlow::Continue(PreparedRequestScope { state }))
    }
}

/// A dispatcher paired with the operations that own its requests.
pub struct RequestTarget {
    dispatcher: Arc<dyn Dispatcher>,
    authority: Option<Box<dyn RequestAuthority>>,
    bounds: precision_resource_bounds::ResourceBounds,
}

impl RequestTarget {
    pub(crate) fn project<S, V>(
        dispatcher: Arc<dyn Dispatcher>,
        operations: Arc<Operations<S, V>>,
    ) -> Self
    where
        S: Store + Send + Sync + 'static,
        V: VersionControl + 'static,
    {
        let bounds = *operations.bounds();
        Self {
            dispatcher,
            authority: Some(Box::new(operations)),
            bounds,
        }
    }

    pub(crate) fn maintenance(
        dispatcher: Arc<dyn Dispatcher>,
        bounds: precision_resource_bounds::ResourceBounds,
    ) -> Self {
        Self {
            dispatcher,
            authority: None,
            bounds,
        }
    }

    pub(crate) fn dispatcher(&self) -> Arc<dyn Dispatcher> {
        Arc::clone(&self.dispatcher)
    }

    pub(crate) const fn bounds(&self) -> &precision_resource_bounds::ResourceBounds {
        &self.bounds
    }

    pub(crate) fn begin(
        &self,
    ) -> Result<ControlFlow<(), Option<PreparedRequestScope>>, RequestAuthorityError> {
        match &self.authority {
            Some(authority) => authority.begin().map(|outcome| outcome.map_continue(Some)),
            None => Ok(ControlFlow::Continue(None)),
        }
    }
}

impl fmt::Debug for RequestTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RequestTarget")
            .field("project", &self.authority.is_some())
            .finish_non_exhaustive()
    }
}
