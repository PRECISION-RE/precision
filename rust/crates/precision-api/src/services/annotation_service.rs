use std::sync::Arc;

use connectrpc::{ConnectError, ErrorCode, RequestContext, ServiceRequest, ServiceResult};
use precision_contract::precision::annotation::v1::{
    AcknowledgeConflictRequest, AcknowledgeConflictResponse, AnnotationService,
    CommentAddressRequest, CommentAddressResponse, DecideFactRequest, DecideFactResponse,
    GetAnnotationsRequest, GetAnnotationsResponse, GetArbitrationPolicyRequest,
    GetArbitrationPolicyResponse, GetClaimsRequest, GetClaimsResponse, GetExaminedEvidenceRequest,
    GetExaminedEvidenceResponse, GetFactsRequest, GetFactsResponse, ListConflictsRequest,
    ListConflictsResponse, OverrideArbitrationPolicyRequest, OverrideArbitrationPolicyResponse,
    RedoRequest, RedoResponse, RenameFunctionRequest, RenameFunctionResponse,
    ResolveConflictRequest, ResolveConflictResponse, RetractClaimRequest, RetractClaimResponse,
    SetSourceActivationRequest, SetSourceActivationResponse, UndoRequest, UndoResponse,
};
use precision_journal::Sequence;

use precision_store::Store;
use precision_version_control::VersionControl;

use super::api_state::ApiState;
use super::response_cap::response_cap;
use crate::attribution::AttributionHeaders;
use crate::errors::{ErrorCodes, RequestValidation};

use crate::mapping::{
    AnnotationMapping, ClaimInputMapping, ElementMapping, EvidenceInputMapping,
    ExaminedAnalysisMapping, NativeListingMapping, PageFitter, PageSize, PolicyInputMapping,
    PolicyMapping, ResponseEncoding, SourceControlMapping,
};

/// Attributed fact decisions, retained assertions, computed resolution and conflict queries.
#[derive(Debug)]
pub struct AnnotationHandlers<S: Store, V: VersionControl> {
    state: Arc<ApiState<S, V>>,
}

impl<S: Store, V: VersionControl> AnnotationHandlers<S, V> {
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
impl<S, V> AnnotationService for AnnotationHandlers<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    async fn resolve_conflict(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, ResolveConflictRequest>,
    ) -> ServiceResult<ResolveConflictResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let conflict = crate::mapping::ConflictInputMapping::conflict(&message.conflict_id)?;
        let revision = crate::mapping::ConflictInputMapping::revision(&message.expected_revision)?;
        let choice = crate::mapping::ConflictResolutionInputMapping::choice(
            &message,
            self.state.operations().bounds(),
        )?;
        let receipt = self
            .state
            .blocking_stoppable(move |operations| {
                operations
                    .resolve_conflict(conflict, revision, choice, &who)
                    .map_err(ErrorCodes::of)
            })
            .await?;
        Ok(ResolveConflictResponse {
            receipt: AnnotationMapping::receipt(receipt).into(),
            ..Default::default()
        }
        .into())
    }

    async fn acknowledge_conflict(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, AcknowledgeConflictRequest>,
    ) -> ServiceResult<AcknowledgeConflictResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let conflict = crate::mapping::ConflictInputMapping::conflict(&message.conflict_id)?;
        let revision = crate::mapping::ConflictInputMapping::revision(&message.expected_revision)?;
        let receipt = self
            .state
            .blocking_stoppable(move |operations| {
                operations
                    .acknowledge_conflict(conflict, revision, &who)
                    .map_err(ErrorCodes::of)
            })
            .await?;
        Ok(AcknowledgeConflictResponse {
            receipt: AnnotationMapping::receipt(receipt).into(),
            ..Default::default()
        }
        .into())
    }

    async fn get_arbitration_policy(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, GetArbitrationPolicyRequest>,
    ) -> ServiceResult<GetArbitrationPolicyResponse> {
        RequestValidation::check(&request.to_owned_message())?;
        let policy = self
            .state
            .blocking(move |operations| operations.arbitration_policy().map_err(ErrorCodes::of))
            .await?;
        Ok(GetArbitrationPolicyResponse {
            policy: PolicyMapping::policy(&policy).into(),
            ..Default::default()
        }
        .into())
    }

    async fn override_arbitration_policy(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, OverrideArbitrationPolicyRequest>,
    ) -> ServiceResult<OverrideArbitrationPolicyResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let target = PolicyInputMapping::target(&message.target)?;
        let policy = PolicyInputMapping::policy(&message.policy, self.state.operations().bounds())?;
        let receipt = self
            .state
            .blocking_stoppable(move |operations| {
                operations
                    .override_arbitration_policy(target, policy, &who)
                    .map_err(ErrorCodes::of)
            })
            .await?;
        Ok(OverrideArbitrationPolicyResponse {
            receipt: AnnotationMapping::receipt(receipt).into(),
            ..Default::default()
        }
        .into())
    }

    async fn set_source_activation(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, SetSourceActivationRequest>,
    ) -> ServiceResult<SetSourceActivationResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let selector = SourceControlMapping::parse_selector(&message.selector)?;
        let activation = SourceControlMapping::parse_activation(message.activation)?;
        let receipt = self
            .state
            .blocking_stoppable(move |operations| {
                operations
                    .set_source_activation(selector, activation, &who)
                    .map_err(ErrorCodes::of)
            })
            .await?;
        Ok(SetSourceActivationResponse {
            receipt: AnnotationMapping::receipt(receipt).into(),
            ..Default::default()
        }
        .into())
    }

    async fn decide_fact(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, DecideFactRequest>,
    ) -> ServiceResult<DecideFactResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let subject = ElementMapping::subject(&message.subject)?;
        let value = ClaimInputMapping::value(&message.value, self.state.operations().bounds())?;
        let receipt = self
            .state
            .blocking_stoppable(move |operations| {
                operations
                    .decide_fact(subject, value, &who)
                    .map_err(ErrorCodes::of)
            })
            .await?;
        Ok(DecideFactResponse {
            receipt: AnnotationMapping::receipt(receipt).into(),
            ..DecideFactResponse::default()
        }
        .into())
    }

    async fn get_facts(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, GetFactsRequest>,
    ) -> ServiceResult<GetFactsResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let subject = ElementMapping::subject(&message.subject)?;
        let facts = self
            .state
            .blocking_stoppable(move |operations| {
                operations.element_facts(subject).map_err(ErrorCodes::of)
            })
            .await?;
        Ok(crate::ResolvedFactMapping::facts(&facts).into())
    }

    async fn get_claims(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, GetClaimsRequest>,
    ) -> ServiceResult<GetClaimsResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let subject = ElementMapping::subject(&message.subject)?;
        let claims = self
            .state
            .blocking_stoppable(move |operations| {
                operations.claims(subject).map_err(ErrorCodes::of)
            })
            .await?;
        Ok(crate::ClaimMapping::claims(&claims).into())
    }

    async fn retract_claim(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, RetractClaimRequest>,
    ) -> ServiceResult<RetractClaimResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let subject = ElementMapping::subject(&message.subject)?;
        let claim = ClaimInputMapping::identity(&message.claim_id)?;
        let receipt = self
            .state
            .blocking_stoppable(move |operations| {
                operations
                    .retract_claim(subject, claim, &who)
                    .map_err(ErrorCodes::of)
            })
            .await?;
        Ok(RetractClaimResponse {
            receipt: AnnotationMapping::receipt(receipt).into(),
            ..RetractClaimResponse::default()
        }
        .into())
    }

    async fn rename_function(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, RenameFunctionRequest>,
    ) -> ServiceResult<RenameFunctionResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let element = ElementMapping::element(&message.element)?;
        let name = message.new_name;
        let receipt = self
            .state
            .blocking_stoppable(move |operations| {
                operations
                    .rename_function(element, &name, &who)
                    .map_err(ErrorCodes::of)
            })
            .await?;
        Ok(RenameFunctionResponse {
            receipt: AnnotationMapping::receipt(receipt).into(),
            ..RenameFunctionResponse::default()
        }
        .into())
    }

    async fn comment_address(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, CommentAddressRequest>,
    ) -> ServiceResult<CommentAddressResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let element = ElementMapping::element(&message.element)?;
        let text = message.text;
        let receipt = self
            .state
            .blocking_stoppable(move |operations| {
                operations
                    .comment_address(element, &text, &who)
                    .map_err(ErrorCodes::of)
            })
            .await?;
        Ok(CommentAddressResponse {
            receipt: AnnotationMapping::receipt(receipt).into(),
            ..CommentAddressResponse::default()
        }
        .into())
    }

    async fn undo(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, UndoRequest>,
    ) -> ServiceResult<UndoResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let target = message.sequence.map(Sequence::new);
        let receipt = self
            .state
            .blocking_stoppable(move |operations| {
                operations.undo(target, &who).map_err(ErrorCodes::of)
            })
            .await?;
        Ok(UndoResponse {
            receipt: AnnotationMapping::receipt(receipt).into(),
            ..UndoResponse::default()
        }
        .into())
    }

    async fn redo(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, RedoRequest>,
    ) -> ServiceResult<RedoResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let target = message.sequence.map(Sequence::new);
        let receipt = self
            .state
            .blocking_stoppable(move |operations| {
                operations.redo(target, &who).map_err(ErrorCodes::of)
            })
            .await?;
        Ok(RedoResponse {
            receipt: AnnotationMapping::receipt(receipt).into(),
            ..RedoResponse::default()
        }
        .into())
    }

    async fn get_annotations(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, GetAnnotationsRequest>,
    ) -> ServiceResult<GetAnnotationsResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let element = ElementMapping::element(&message.element)?;
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let annotations = operations.annotations(element).map_err(ErrorCodes::of)?;
                Ok(annotations
                    .map_continue(|annotations| AnnotationMapping::annotations(&annotations)))
            })
            .await?;
        Ok(response.into())
    }

    async fn list_conflicts(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, ListConflictsRequest>,
    ) -> ServiceResult<ListConflictsResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let input = message
            .input
            .as_deref()
            .map(ElementMapping::input)
            .transpose()?;
        let response =
            self.state
                .blocking_stoppable(move |operations| {
                    let details = operations.conflict_details().map_err(ErrorCodes::of)?;
                    Ok::<_, ConnectError>(details.map_continue(|details| {
                        AnnotationMapping::conflict_details(&details, input)
                    }))
                })
                .await?;
        Ok(response.into())
    }

    async fn get_examined_evidence(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, GetExaminedEvidenceRequest>,
    ) -> ServiceResult<GetExaminedEvidenceResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let address = EvidenceInputMapping::address(&message.evidence_address)?;
        let after =
            EvidenceInputMapping::after(address, message.page_token.as_deref().unwrap_or(""))?;
        let binding = address.identity().to_string();
        let limit = PageSize::coerce(message.page_size, self.state.operations().bounds())?;
        let fitter = PageFitter {
            limit,
            cap: response_cap(&self.state, message.max_page_bytes),
            encoding: ResponseEncoding::of(&ctx)?,
            item_field: "namespaces",
        };
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let outcome = operations
                    .namespace_evidence_window_with(address, after, limit, |window, budget| {
                        fitter
                            .fit_with_budget(
                                &window,
                                &binding,
                                |item, budget| {
                                    NativeListingMapping::project_examined_evidence(
                                        &item.1, address, budget,
                                    )
                                },
                                |(position, _)| *position,
                                ExaminedAnalysisMapping::evidence_page,
                                budget,
                            )
                            .map(std::ops::ControlFlow::Continue)
                    })
                    .map_err(ErrorCodes::of)?;
                super::api_state::complete_projection(outcome)
            })
            .await?
            .ok_or_else(|| {
                ConnectError::new(
                    ErrorCode::NotFound,
                    "the examined evidence holds no such chunk",
                )
            })?;
        Ok(response.into())
    }
}
