use std::future::Future;
use std::sync::Arc;

use connectrpc::{ConnectError, ErrorCode, RequestContext, ServiceRequest, ServiceResult};
use precision_contract::precision::store::v1::{
    GetStoreAdmissionRequest, GetStoreAdmissionResponse, LiftStoreLayoutRequest,
    LiftStoreLayoutResponse, StoreLifecycleService,
};
use precision_operations::OperationError;
use precision_project::lift_store_layout_on;
use precision_store::Store;

use super::maintenance_state::{MaintenanceState, Standing};
use super::readmission_failure::ReadmissionFailure;
use crate::attribution::AttributionHeaders;
use crate::errors::{ErrorCodes, RequestValidation};
use crate::mapping::StoreLifecycleMapping;
use crate::services::blocking_call;

/// The message of a request that arrives between the lift and the opening of the project.
const OPENING_MESSAGE: &str =
    "the store was lifted and the project is opening over it; retry the request";

/// The handlers of the store lifecycle operations over the store a maintenance daemon holds.
#[derive(Debug)]
pub struct MaintenanceHandlers<S: Store + Clone> {
    state: Arc<MaintenanceState<S>>,
}

impl<S: Store + Clone> MaintenanceHandlers<S> {
    /// The handlers over the shared state of the maintenance API.
    #[must_use]
    pub const fn new(state: Arc<MaintenanceState<S>>) -> Self {
        Self { state }
    }
}

/// The error of a request that finds the store released to the project, or lifted and not yet opened.
pub(super) fn opening() -> ConnectError {
    ConnectError::new(ErrorCode::Unavailable, OPENING_MESSAGE)
}

/// The error of a request after the opening of the project over the lifted store failed: the store is held, the layout
/// is admitted, and the project cannot be served.
pub(super) fn readmission_failed(failure: &ReadmissionFailure) -> ConnectError {
    ConnectError::new(
        ErrorCode::FailedPrecondition,
        format!(
            "the store was lifted but the project cannot be opened over it ({}): {}; the process that holds the store logged the cause, and the project opens after the cause is removed and that process is restarted",
            failure.class().name(),
            failure.class().description()
        ),
    )
}

/// The error a request that needs a served project receives, from how the store stands.
///
/// A refused store answers its typed refusal; a store lifted and not yet served answers that the project is opening;
/// a store whose opening failed answers the class of the failure. Every operation but the lift is answered here, so a
/// client never reads a store as admitted before a project serves it.
pub(super) fn standing_error(standing: &Standing) -> ConnectError {
    match standing {
        Standing::Refused(refusal) => StoreLifecycleMapping::refusal_error(refusal),
        Standing::Released | Standing::Opening => opening(),
        Standing::Failed(failure) => readmission_failed(failure),
        Standing::Stopped => ConnectError::new(
            ErrorCode::Canceled,
            "the server stopped opening the project",
        ),
    }
}

#[allow(
    refining_impl_trait,
    reason = "the guide form of a handler is an async fn, whose signature refines the generated trait's"
)]
impl<S> StoreLifecycleService for MaintenanceHandlers<S>
where
    S: Store + Clone + Send + Sync + 'static,
{
    fn get_store_admission(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, GetStoreAdmissionRequest>,
    ) -> impl Future<Output = ServiceResult<GetStoreAdmissionResponse>> + Send {
        std::future::ready(
            RequestValidation::check(&request.to_owned_message()).and_then(|()| {
                match self.state.standing() {
                    Standing::Refused(refusal) => {
                        Ok(StoreLifecycleMapping::refused(refusal).into())
                    }
                    other => Err(standing_error(&other)),
                }
            }),
        )
    }

    async fn lift_store_layout(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, LiftStoreLayoutRequest>,
    ) -> ServiceResult<LiftStoreLayoutResponse> {
        RequestValidation::check(&request.to_owned_message())?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let state = Arc::clone(&self.state);
        let response = blocking_call(move || {
            let guard = state.store();
            let store = guard.as_ref().ok_or_else(opening)?;
            // A store whose lift commit failed refuses writes until it is reopened: a retry would learn nothing.
            if let Some(refusal) = state.reopen_required() {
                return Err(StoreLifecycleMapping::refusal_error(&refusal));
            }
            let lifted = lift_store_layout_on(store, state.options(), &who).map_err(|error| {
                if !error.requires_store_reopen() {
                    return ErrorCodes::of(OperationError::from(error));
                }
                // The first answer names the remedy the next ones will: the lift failed in a way only a reopened
                // store can recover from. The cause stays in the log with its whole chain.
                let refusal = StoreLifecycleMapping::reopen_required();
                state.refuse_until_reopened(refusal.clone());
                let failure = OperationError::from(error);
                tracing::error!(
                    cause = %crate::errors::ErrorDiagnostic::Chain(&failure),
                    "the commit of the store layout lift failed; the store must be reopened"
                );
                StoreLifecycleMapping::refusal_error(&refusal)
            })?;
            state.signal_lifted();
            Ok(StoreLifecycleMapping::lift(&lifted))
        })
        .await?;
        Ok(response.into())
    }
}
