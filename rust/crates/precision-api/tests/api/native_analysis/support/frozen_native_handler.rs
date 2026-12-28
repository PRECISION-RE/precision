use crate::support::Harness;
use buffa::Message;
use connectrpc::{ConnectError, RequestContext, ServiceRequest, ServiceResult};
use precision_contract::precision::analysis::v1 as current;
use precision_fixtures::legacy_contract::precision::analysis::v1 as frozen;
use precision_transport::LocalTransport;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// Frozen generated dispatch backed by actual current native operations for the positive control.
#[derive(Debug)]
pub(in crate::native_analysis) struct FrozenNativeHandler {
    current: LocalTransport,
    calls: Arc<AtomicUsize>,
}

impl FrozenNativeHandler {
    pub(in crate::native_analysis) fn new(
        current: LocalTransport,
        calls: Arc<AtomicUsize>,
    ) -> Self {
        Self { current, calls }
    }
}

macro_rules! unrelated_methods {
    ($( $method:ident($request:ident) -> $response:ident; )*) => {
        $(
            #[expect(
                clippy::unused_async_trait_impl,
                reason = "the generated service trait declares an async method"
            )]
            async fn $method(
                &self,
                _ctx: RequestContext,
                _request: ServiceRequest<'_, frozen::$request>,
            ) -> ServiceResult<frozen::$response> {
                Err(ConnectError::unimplemented("the frozen peer fixture serves recompute only"))
            }
        )*
    };
}

#[allow(
    refining_impl_trait,
    reason = "async handlers refine the generated service trait"
)]
impl frozen::NativeAnalysisService for FrozenNativeHandler {
    unrelated_methods! {
        get_native_analysis_status(GetNativeAnalysisStatusRequest) -> GetNativeAnalysisStatusResponse;
        produce_native_analysis(ProduceNativeAnalysisRequest) -> ProduceNativeAnalysisResponse;
        select_native_analysis(SelectNativeAnalysisRequest) -> SelectNativeAnalysisResponse;
        deselect_native_analysis(DeselectNativeAnalysisRequest) -> DeselectNativeAnalysisResponse;
    }

    async fn recompute_selected_analysis(
        &self,
        ctx: RequestContext,
        _request: ServiceRequest<'_, frozen::RecomputeSelectedAnalysisRequest>,
    ) -> ServiceResult<frozen::RecomputeSelectedAnalysisResponse> {
        let who = precision_api::AttributionHeaders::read(ctx.headers())?;
        self.calls.fetch_add(1, Ordering::SeqCst);
        let client =
            current::NativeAnalysisServiceClient::new(self.current.clone(), Harness::config(&who));
        let actual = client
            .recompute_selected_analysis_with_response_budget(
                current::RecomputeSelectedAnalysisRequest::default(),
            )
            .await?
            .into_owned();
        let bytes = connectrpc::codec::encode_proto(&actual)?;
        let response = frozen::RecomputeSelectedAnalysisResponse::decode_from_slice(&bytes)
            .map_err(|source| {
                ConnectError::internal(
                    "native fixture response cannot decode under the frozen contract",
                )
                .with_source(source)
            })?;
        Ok(response.into())
    }
}
