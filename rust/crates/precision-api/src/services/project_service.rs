use std::sync::Arc;

use connectrpc::{RequestContext, ServiceRequest, ServiceResult};
use precision_contract::precision::project::v1::{
    CheckpointRequest, CheckpointResponse, GetStatusRequest, GetStatusResponse, ProjectService,
};
use precision_store::Store;
use precision_version_control::VersionControl;

use super::api_state::ApiState;
use crate::errors::{ErrorCodes, RequestValidation};
use crate::mapping::ProjectMapping;

/// The handlers of the operations on the project as a whole.
#[derive(Debug)]
pub struct ProjectHandlers<S: Store, V: VersionControl> {
    state: Arc<ApiState<S, V>>,
}

impl<S: Store, V: VersionControl> ProjectHandlers<S, V> {
    /// The handlers over the shared state of the API.
    #[must_use]
    pub const fn new(state: Arc<ApiState<S, V>>) -> Self {
        Self { state }
    }
}

#[allow(
    refining_impl_trait,
    reason = "the guide form of a handler is an async fn, whose signature refines the generated trait's"
)]
impl<S, V> ProjectService for ProjectHandlers<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    async fn checkpoint(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, CheckpointRequest>,
    ) -> ServiceResult<CheckpointResponse> {
        RequestValidation::check(&request.to_owned_message())?;
        let response = self
            .state
            .blocking(move |operations| {
                let checkpoint = operations.checkpoint().map_err(ErrorCodes::of)?;
                Ok(ProjectMapping::checkpoint(&checkpoint))
            })
            .await?;
        Ok(response.into())
    }

    async fn get_status(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, GetStatusRequest>,
    ) -> ServiceResult<GetStatusResponse> {
        RequestValidation::check(&request.to_owned_message())?;
        let response = self
            .state
            .blocking(move |operations| {
                let status = operations.status().map_err(ErrorCodes::of)?;
                Ok(ProjectMapping::status(&status))
            })
            .await?;
        Ok(response.into())
    }
}
