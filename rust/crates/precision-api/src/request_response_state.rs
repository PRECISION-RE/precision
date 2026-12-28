use std::any::Any;
use std::sync::{Arc, Mutex, OnceLock};

use precision_resource_bounds::LiveMemoryReservation;

use crate::request_response_error::RequestResponseError;
use crate::request_target::RequestResources;

/// Original request authority and the response offer supplied by its decoder.
pub(crate) struct RequestResponseState {
    pub(super) owner: Arc<dyn Any + Send + Sync>,
    pub(super) resources: Arc<dyn RequestResources>,
    pub(super) response_offer: crate::request_response_offer::RequestResponseOffer,
    pub(super) terminal_output:
        Mutex<Option<(LiveMemoryReservation, Option<connectrpc::ConnectError>)>>,
    pub(super) terminal_diagnostic: OnceLock<Arc<crate::response::RecomputeDiagnostic>>,
    pub(super) storage: LiveMemoryReservation,
}

impl RequestResponseState {
    #[expect(
        clippy::result_large_err,
        reason = "a refused output returns to its caller without an allocation no account covers"
    )]
    pub(crate) fn install_terminal_output(
        &self,
        admission: LiveMemoryReservation,
        cause: Option<connectrpc::ConnectError>,
    ) -> Result<(), (LiveMemoryReservation, Option<connectrpc::ConnectError>)> {
        let mut output = self
            .terminal_output
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if output.is_some() {
            return Err((admission, cause));
        }
        *output = Some((admission, cause));
        Ok(())
    }

    pub(crate) fn take_terminal_output(
        &self,
    ) -> Option<(LiveMemoryReservation, Option<connectrpc::ConnectError>)> {
        self.terminal_output
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    pub(crate) fn terminal_diagnostic(&self) -> Option<&Arc<crate::response::RecomputeDiagnostic>> {
        self.terminal_diagnostic.get()
    }

    pub(crate) fn from_request(
        context: &connectrpc::RequestContext,
    ) -> Result<Arc<Self>, RequestResponseError> {
        context
            .request_owner()
            .and_then(connectrpc::RequestOwner::get::<Self>)
            .ok_or(RequestResponseError::MissingAuthority)
    }

    pub(crate) fn record_offer(
        &self,
        offer: Option<u64>,
        connect_terminal: bool,
    ) -> Result<std::ops::ControlFlow<()>, crate::request_response_error::RequestResponseError>
    {
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let checkpoint = self.resources.context().checkpoint();
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        checkpoint?;
        let recorded = self.response_offer.record(offer)?;
        if recorded.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        if !connect_terminal {
            return Ok(std::ops::ControlFlow::Continue(()));
        }
        let server = self
            .resources
            .bounds()
            .limit(precision_resource_bounds::ResourceBound::ApiResponseSize);
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let capacity = self.response_offer.terminal_capacity(server)?;
        if capacity.is_none() {
            return Err(crate::request_response_error::RequestResponseError::OfferNotRecorded);
        }
        Ok(std::ops::ControlFlow::Continue(()))
    }

    #[cfg(test)]
    fn offer(&self) -> Option<crate::request_response_offer::DecodedOffer> {
        self.response_offer.get()
    }

    pub(crate) fn response_capacity(&self) -> Option<u64> {
        self.response_offer.capacity(
            self.resources
                .bounds()
                .limit(precision_resource_bounds::ResourceBound::ApiResponseSize),
        )
    }

    pub(crate) fn original<S, V>(
        &self,
        expected: &precision_operations::Operations<S, V>,
    ) -> Result<Arc<precision_operations::RequestScope<S, V>>, RequestResponseError>
    where
        S: precision_store::Store + Send + Sync + 'static,
        V: precision_version_control::VersionControl + 'static,
    {
        let scope = Arc::clone(&self.owner)
            .downcast::<precision_operations::RequestScope<S, V>>()
            .map_err(|_| RequestResponseError::ForeignAuthority)?;
        if !std::ptr::eq(scope.operations(), expected) {
            return Err(RequestResponseError::ForeignAuthority);
        }
        Ok(scope)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{
        BoundDeclarations, BoundRole, ResourceBound, ResourceBounds, RootResourceScope,
    };

    struct UnreachedResources;

    impl RequestResources for UnreachedResources {
        fn context(&self) -> &precision_pass_host::PassContext {
            panic!("a prior stop must precede the request checkpoint")
        }

        fn bounds(&self) -> &ResourceBounds {
            panic!("a prior stop must precede bounds access")
        }
    }

    #[test]
    fn a_prior_typed_stop_prevents_offer_publication() {
        let declarations: BoundDeclarations = [(ResourceBound::PassMemory, BoundRole::Attestation)]
            .into_iter()
            .collect();
        let (root, _frame, _scratch) = RootResourceScope::new(
            &ResourceBounds::default(),
            &declarations,
            size_of::<RootResourceScope>(),
            0,
        )
        .unwrap();
        let storage = root
            .owner()
            .resources()
            .reserve_live_memory(&root.memory(), 1)
            .unwrap();
        let state = RequestResponseState {
            owner: Arc::new(()),
            resources: Arc::new(UnreachedResources),
            response_offer: crate::request_response_offer::RequestResponseOffer::default(),
            terminal_output: Mutex::new(None),
            terminal_diagnostic: OnceLock::new(),
            storage,
        };
        let result = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            assert!(matches!(
                state.record_offer(Some(17), true),
                Ok(std::ops::ControlFlow::Break(()))
            ));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
        assert_eq!(state.offer(), None);
    }
}
