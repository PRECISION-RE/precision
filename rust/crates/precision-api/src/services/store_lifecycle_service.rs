use std::future::Future;

use connectrpc::{RequestContext, ServiceRequest, ServiceResult};
use precision_attribution::{AttributionRecord, DecisionOrigin};
use precision_contract::precision::store::v1::{
    GetStoreAdmissionRequest, GetStoreAdmissionResponse, LiftStoreLayoutRequest,
    LiftStoreLayoutResponse, StoreLifecycleService,
};
use precision_journal::{JournalError, StoreSchemaAdmission};
use precision_operations::OperationError;

use crate::attribution::AttributionHeaders;
use crate::errors::{ErrorCodes, RequestValidation};
use crate::mapping::StoreLifecycleMapping;

/// The handlers of the store lifecycle operations over a store this build admits.
///
/// A project is open, so the store is admitted: the status says so, and a lift has nothing to lift. The lift of a
/// refused store is served by the maintenance API, which holds the store while no project is open over it.
#[derive(Debug, Clone, Copy, Default)]
pub struct StoreLifecycleHandlers;

/// Why a lift of an admitted store is refused: a request that does not state a human decision first, then the
/// absence of a refusal.
fn lift_refusal_of_admitted_store(who: &AttributionRecord) -> JournalError {
    if who.decision_origin() == DecisionOrigin::Human {
        JournalError::StoreLayoutNotRefused {
            admission: Box::new(StoreSchemaAdmission::Current),
        }
    } else {
        JournalError::StoreLayoutLiftRequiresHuman
    }
}

#[allow(
    refining_impl_trait,
    reason = "the guide form of a handler is an async fn, whose signature refines the generated trait's"
)]
impl StoreLifecycleService for StoreLifecycleHandlers {
    fn get_store_admission(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, GetStoreAdmissionRequest>,
    ) -> impl Future<Output = ServiceResult<GetStoreAdmissionResponse>> + Send {
        std::future::ready(
            RequestValidation::check(&request.to_owned_message())
                .map(|()| StoreLifecycleMapping::admitted().into()),
        )
    }

    fn lift_store_layout(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, LiftStoreLayoutRequest>,
    ) -> impl Future<Output = ServiceResult<LiftStoreLayoutResponse>> + Send {
        let refused = RequestValidation::check(&request.to_owned_message())
            .and_then(|()| AttributionHeaders::read(ctx.headers()))
            .and_then(|who| {
                Err(ErrorCodes::of(OperationError::from(
                    lift_refusal_of_admitted_store(&who),
                )))
            });
        std::future::ready(refused)
    }
}
