use super::ApiState;
use super::api_state::complete_projection;
use super::response_cap::response_cap;
use crate::mapping::{
    AnnotationMapping, ClaimInputMapping, EncodedResponse, NativeAnalysisMapping,
    NativeInputMapping, NativeListingMapping, NativeMetadataMapping, NativeSourceMapping,
    PageFitter, PageSize, PageToken, ProjectedPage, ResponseEncoding,
};
use crate::{AttributionHeaders, ErrorCodes, RequestValidation};
use connectrpc::{ConnectError, ErrorCode, RequestContext, ServiceRequest, ServiceResult};
use precision_binary_model::InputIdentity;
use precision_contract::precision::analysis::v1 as wire;
use precision_journal::{AnalysisRevision, EvidenceKind, NamespaceSource, PayloadPageRequest};
use precision_operations::Operations;
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBound;
use precision_store::Store;
use precision_version_control::VersionControl;
use std::ops::ControlFlow;
use std::sync::Arc;

/// Native producer operations over the existing shared coordinator and catalog.
#[derive(Debug)]
pub struct NativeAnalysisHandlers<S: Store, V: VersionControl> {
    state: Arc<ApiState<S, V>>,
}

impl<S: Store, V: VersionControl> NativeAnalysisHandlers<S, V> {
    /// Native handlers sharing the API's project and operations state.
    #[must_use]
    pub const fn new(state: Arc<ApiState<S, V>>) -> Self {
        Self { state }
    }
}

#[allow(
    refining_impl_trait,
    reason = "async handler signatures refine the generated service trait"
)]
impl<S, V> wire::NativeAnalysisService for NativeAnalysisHandlers<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    async fn get_native_analysis_status(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, wire::GetNativeAnalysisStatusRequest>,
    ) -> ServiceResult<wire::GetNativeAnalysisStatusResponse> {
        RequestValidation::check(&request.to_owned_message())?;
        let response = self
            .state
            .blocking_stoppable(|operations| {
                let std::ops::ControlFlow::Continue(summary) =
                    operations.analysis_summary().map_err(ErrorCodes::of)?
                else {
                    return Ok(std::ops::ControlFlow::Break(()));
                };
                let std::ops::ControlFlow::Continue(usage) =
                    operations.catalog_usage().map_err(ErrorCodes::of)?
                else {
                    return Ok(std::ops::ControlFlow::Break(()));
                };
                Ok(std::ops::ControlFlow::Continue(
                    NativeAnalysisMapping::status_summary(
                        &summary,
                        operations.invocation_count(),
                        &usage,
                        operations.bounds(),
                        &operations.unverified_namespaces(),
                    ),
                ))
            })
            .await?;
        Ok(response.into())
    }

    async fn list_native_selections(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ListNativeSelectionsRequest>,
    ) -> ServiceResult<wire::ListNativeSelectionsResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let (expected, after) = split_cursor(
            PageToken::<precision_operations::SelectionDigest>::read(&message.page_token)?,
        );
        let after = after
            .as_deref()
            .map(NativeInputMapping::namespace)
            .transpose()?;
        let limit = PageSize::coerce(message.page_size, self.state.operations().bounds())?;
        let fitter = PageFitter {
            limit,
            cap: response_cap(&self.state, message.max_page_bytes),
            encoding: ResponseEncoding::of(&ctx)?,
            item_field: "selections",
        };
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let projected = operations
                    .selections_page_with(after, limit, expected, |page, digest, budget| {
                        fitter
                            .fit_with_budget(
                                &page,
                                &digest,
                                NativeListingMapping::project_selection,
                                |selection| selection.namespace.identity(),
                                NativeListingMapping::selections_response,
                                budget,
                            )
                            .map(std::ops::ControlFlow::Continue)
                    })
                    .map_err(ErrorCodes::of)?;
                complete_projection(projected)
            })
            .await?;
        Ok(response.into())
    }

    async fn list_native_namespace_evidence_from_source(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ListNativeNamespaceEvidenceRequest>,
    ) -> ServiceResult<wire::ListNativeNamespaceEvidenceResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let namespace = NativeInputMapping::namespace(&message.namespace_id)?;
        let source = NativeSourceMapping::parse(message.source)?;
        let kind = evidence_kind(&message)?;
        let tag = format!("{kind:?}");
        let (binding, after) =
            match PageToken::<(InputIdentity, NamespaceSource, String)>::read(&message.page_token)?
            {
                Some(cursor) if cursor.binding.1 == source && cursor.binding.2 == tag => {
                    (Some(cursor.binding.0), Some(parse_ordinal(&cursor.after)?))
                }
                Some(_) => return Err(invalid_page_token()),
                None => (None, None),
            };
        let limit = PageSize::coerce(message.page_size, self.state.operations().bounds())?;
        let query = PayloadPageRequest::builder()
            .namespace(namespace)
            .source(source)
            .maybe_binding(binding)
            .maybe_after(after)
            .limit(limit)
            .build();
        let fitter = PageFitter {
            limit,
            cap: response_cap(&self.state, message.max_page_bytes),
            encoding: ResponseEncoding::of(&ctx)?,
            item_field: "rows",
        };
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let projected = operations
                    .project_namespace_rows_page(
                        &query,
                        kind,
                        ProjectedPage::default(),
                        |page, index, evidence, budget| {
                            page.push(
                                fitter.limit,
                                index,
                                |budget| NativeListingMapping::project_evidence(evidence, budget),
                                budget,
                            )
                        },
                        |page, binding, budget| {
                            let available = binding.is_some();
                            let binding = binding.map(|binding| (binding, source, tag));
                            page.fit(
                                fitter,
                                &binding,
                                |kept, refusals, token| {
                                    NativeListingMapping::evidence_response(
                                        source, available, kept, refusals, token,
                                    )
                                },
                                budget,
                            )
                        },
                    )
                    .map_err(ErrorCodes::of)?;
                complete_projection(projected)
            })
            .await?;
        Ok(response.into())
    }

    async fn list_native_namespaces_from_source<'a>(
        &'a self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ListNativeNamespacesRequest>,
    ) -> ServiceResult<
        impl connectrpc::Encodable<wire::ListNativeNamespacesResponse> + Send + use<'a, S, V>,
    > {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let source = NativeSourceMapping::parse(message.source)?;
        let (binding, after) =
            match PageToken::<(InputIdentity, NamespaceSource)>::read(&message.page_token)? {
                Some(cursor) if cursor.binding.1 == source => {
                    (Some(cursor.binding.0), Some(cursor.after))
                }
                Some(_) => return Err(invalid_page_token()),
                None => (None, None),
            };
        let after = after
            .as_deref()
            .map(NativeInputMapping::namespace)
            .transpose()?;
        let requested = PageSize::coerce(message.page_size, self.state.operations().bounds())?;
        let cap = response_cap(&self.state, message.max_page_bytes);
        let encoding = ResponseEncoding::of(&ctx)?;
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let ControlFlow::Continue(limit) = namespace_page_limit(operations, requested)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let query = precision_journal::NamespaceMetadataPageRequest::builder()
                    .source(source)
                    .maybe_binding(binding)
                    .maybe_after(after)
                    .limit(limit)
                    .build();
                let fitter = PageFitter {
                    limit,
                    cap,
                    encoding,
                    item_field: "namespaces",
                };
                let projected = operations
                    .namespace_metadata_page_with(&query, |page, budget, checkpoint| {
                        encode_namespace_page(operations, page, fitter, source, budget, checkpoint)
                    })
                    .map_err(ErrorCodes::of)?;
                complete_projection(projected)
            })
            .await?;
        Ok(connectrpc::Response::new(response).compress(false))
    }

    async fn list_native_namespace_claims_from_source(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ListNativeNamespaceClaimsRequest>,
    ) -> ServiceResult<wire::ListNativeNamespaceClaimsResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let namespace = NativeInputMapping::namespace(&message.namespace_id)?;
        let source = NativeSourceMapping::parse(message.source)?;
        let (binding, after) =
            match PageToken::<(InputIdentity, NamespaceSource)>::read(&message.page_token)? {
                Some(cursor) if cursor.binding.1 == source => {
                    (Some(cursor.binding.0), Some(cursor.after))
                }
                Some(_) => return Err(invalid_page_token()),
                None => (None, None),
            };
        let after = after
            .as_deref()
            .map(ClaimInputMapping::identity)
            .transpose()?;
        let limit = PageSize::coerce(message.page_size, self.state.operations().bounds())?;
        let query = PayloadPageRequest::builder()
            .namespace(namespace)
            .source(source)
            .maybe_binding(binding)
            .maybe_after(after)
            .limit(limit)
            .build();
        let fitter = PageFitter {
            limit,
            cap: response_cap(&self.state, message.max_page_bytes),
            encoding: ResponseEncoding::of(&ctx)?,
            item_field: "claims",
        };
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let projected = operations
                    .project_namespace_claims_page(
                        &query,
                        ProjectedPage::default(),
                        |page, claim, budget| {
                            page.push(
                                fitter.limit,
                                claim.id(),
                                |budget| NativeListingMapping::project_claim(claim, budget),
                                budget,
                            )
                        },
                        |page, binding, budget| {
                            let available = binding.is_some();
                            let binding = binding.map(|binding| (binding, source));
                            page.fit(
                                fitter,
                                &binding,
                                |kept, refusals, token| {
                                    NativeListingMapping::claims_response(
                                        source, available, kept, refusals, token,
                                    )
                                },
                                budget,
                            )
                        },
                    )
                    .map_err(ErrorCodes::of)?;
                complete_projection(projected)
            })
            .await?;
        Ok(response.into())
    }

    async fn list_native_claim_owners(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ListNativeClaimOwnersRequest>,
    ) -> ServiceResult<wire::ListNativeClaimOwnersResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let claim = ClaimInputMapping::identity(&message.claim_id)?;
        let (binding, after) =
            split_cursor(PageToken::<AnalysisRevision>::read(&message.page_token)?);
        let after = after
            .as_deref()
            .map(NativeInputMapping::namespace)
            .transpose()?;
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
                let projected = operations
                    .claim_owners_page_with(claim, binding, after, limit, |page, budget| {
                        fitter
                            .fit_with_budget(
                                &page.items,
                                &page.binding,
                                NativeListingMapping::project_owner,
                                |namespace| namespace.identity(),
                                NativeListingMapping::owners_response,
                                budget,
                            )
                            .map(std::ops::ControlFlow::Continue)
                    })
                    .map_err(ErrorCodes::of)?;
                complete_projection(projected)
            })
            .await?;
        Ok(response.into())
    }

    async fn list_native_invocations(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ListNativeInvocationsRequest>,
    ) -> ServiceResult<wire::ListNativeInvocationsResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let (binding, after) = split_cursor(
            PageToken::<precision_operations::InvocationBinding>::read(&message.page_token)?,
        );
        let after = after
            .as_deref()
            .map(NativeInputMapping::namespace)
            .transpose()?;
        let limit = PageSize::coerce(message.page_size, self.state.operations().bounds())?;
        let fitter = PageFitter {
            limit,
            cap: response_cap(&self.state, message.max_page_bytes),
            encoding: ResponseEncoding::of(&ctx)?,
            item_field: "invocations",
        };
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let projected = operations
                    .invocations_page_with(binding, after, limit, |page, budget| {
                        NativeListingMapping::admit_invocations(&page.items, budget)
                            .map_err(ErrorCodes::of)?;
                        fitter
                            .fit_with_budget(
                                &page.items,
                                &page.binding,
                                |item, _budget| Ok(NativeListingMapping::invocation(item)),
                                |observation| observation.namespace.identity(),
                                NativeListingMapping::invocations_response,
                                budget,
                            )
                            .map(std::ops::ControlFlow::Continue)
                    })
                    .map_err(ErrorCodes::of)?;
                complete_projection(projected)
            })
            .await?;
        Ok(response.into())
    }

    async fn produce_native_analysis(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ProduceNativeAnalysisRequest>,
    ) -> ServiceResult<wire::ProduceNativeAnalysisResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let parameters = NativeInputMapping::parameters(
                    &message.parameters,
                    operations.bounds(),
                    &operations.project().clock(),
                )?;
                let initiated_by = operations.tracking_level().project(&who);
                let produced = operations
                    .produce_native_with(
                        parameters.input,
                        &parameters.additional_entries,
                        parameters.minimum_string_characters,
                        |prepared, budget| {
                            NativeAnalysisMapping::prepare_produced(
                                prepared,
                                operations.primary_decoder_name(),
                                &initiated_by,
                                budget,
                            )
                            .map(std::ops::ControlFlow::Continue)
                        },
                    )
                    .map_err(ErrorCodes::of)?;
                Ok(produced.map_continue(|(result, prepared)| {
                    NativeAnalysisMapping::produced_prepared(&result, prepared)
                }))
            })
            .await?;
        Ok(response.into())
    }

    async fn select_native_analysis(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::SelectNativeAnalysisRequest>,
    ) -> ServiceResult<wire::SelectNativeAnalysisResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let expected = NativeInputMapping::revision(&message.expected_revision)?;
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let parameters = NativeInputMapping::parameters(
                    &message.parameters,
                    operations.bounds(),
                    &operations.project().clock(),
                )?;
                let receipt = operations
                    .select_native_analysis(
                        parameters.input,
                        &parameters.additional_entries,
                        parameters.minimum_string_characters,
                        expected,
                        &who,
                    )
                    .map_err(ErrorCodes::of)?;
                Ok(
                    receipt.map_continue(|receipt| wire::SelectNativeAnalysisResponse {
                        receipt: AnnotationMapping::receipt(receipt).into(),
                        ..Default::default()
                    }),
                )
            })
            .await?;
        Ok(response.into())
    }

    async fn confirm_drifted_native_analysis(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ConfirmDriftedNativeAnalysisRequest>,
    ) -> ServiceResult<wire::ConfirmDriftedNativeAnalysisResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let expected = NativeInputMapping::revision(&message.expected_revision)?;
        let namespace = NativeInputMapping::namespace(&message.namespace_id)?;
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let receipt = operations
                    .confirm_drifted_analysis(namespace, expected, &who)
                    .map_err(ErrorCodes::of)?;
                Ok(
                    receipt.map_continue(|receipt| wire::ConfirmDriftedNativeAnalysisResponse {
                        receipt: AnnotationMapping::receipt(receipt).into(),
                        ..Default::default()
                    }),
                )
            })
            .await?;
        Ok(response.into())
    }

    async fn confirm_recovered_native_analysis(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ConfirmRecoveredNativeAnalysisRequest>,
    ) -> ServiceResult<wire::ConfirmRecoveredNativeAnalysisResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let expected = NativeInputMapping::revision(&message.expected_revision)?;
        let confirmation = NativeInputMapping::recovery_confirmation(&message)?;
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let receipt = operations
                    .confirm_recovered_analysis(confirmation, expected, &who)
                    .map_err(ErrorCodes::of)?;
                Ok(
                    receipt.map_continue(|receipt| wire::ConfirmRecoveredNativeAnalysisResponse {
                        receipt: AnnotationMapping::receipt(receipt).into(),
                        ..Default::default()
                    }),
                )
            })
            .await?;
        Ok(response.into())
    }

    async fn deselect_native_analysis(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::DeselectNativeAnalysisRequest>,
    ) -> ServiceResult<wire::DeselectNativeAnalysisResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let expected = NativeInputMapping::revision(&message.expected_revision)?;
        let namespace = NativeInputMapping::namespace(&message.namespace_id)?;
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let receipt = operations
                    .deselect_analysis(namespace, expected, &who)
                    .map_err(ErrorCodes::of)?;
                Ok(
                    receipt.map_continue(|receipt| wire::DeselectNativeAnalysisResponse {
                        receipt: AnnotationMapping::receipt(receipt).into(),
                        ..Default::default()
                    }),
                )
            })
            .await?;
        Ok(response.into())
    }

    async fn recompute_selected_analysis_with_response_budget<'a>(
        &'a self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::RecomputeSelectedAnalysisRequest>,
    ) -> ServiceResult<
        impl connectrpc::Encodable<wire::RecomputeSelectedAnalysisResponse> + Send + use<'a, S, V>,
    > {
        use crate::request_response_error::RequestResponseError;
        use crate::request_response_state::RequestResponseState;

        let prepared = RequestResponseState::from_request(&ctx).map_err(ErrorCodes::internal)?;
        let scope = prepared
            .original(self.state.operations().as_ref())
            .map_err(ErrorCodes::internal)?;
        let diagnostic = prepared.terminal_diagnostic().cloned();
        let cancellation = || {
            diagnostic.as_ref().map_or_else(
                super::api_state::server_cancellation,
                crate::response::RecomputeDiagnostic::cancel,
            )
        };
        let offer = request.view().max_response_bytes;
        match prepared.record_offer(offer, ctx.protocol() == Some(connectrpc::Protocol::Connect)) {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Err(cancellation()),
            Err(cause @ RequestResponseError::TerminalCapacity { .. }) => {
                if let Some(diagnostic) = &diagnostic {
                    return Err(diagnostic.offer(cause));
                }
                if let Some(bodyless) = ctx.extensions().get::<crate::response::BodylessRefusal>() {
                    bodyless.require();
                }
                return Err(ConnectError::resource_exhausted(
                    "response capacity is below the terminal minimum",
                )
                .with_source(cause));
            }
            Err(cause) => return Err(ErrorCodes::internal(cause)),
        }
        let capacity = prepared
            .response_capacity()
            .ok_or_else(|| ErrorCodes::internal(RequestResponseError::OfferNotRecorded))?;
        RequestValidation::check(&wire::RecomputeSelectedAnalysisRequest {
            max_response_bytes: offer,
            ..Default::default()
        })?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let encoding = ResponseEncoding::of(&ctx)?;
        let worker_diagnostic = diagnostic.clone();
        let response = super::blocking_call::blocking_call(move || {
            let initiated_by = scope.operations().tracking_level().project(&who);
            NativeAnalysisMapping::recomputed(
                &scope,
                &initiated_by,
                encoding,
                capacity,
                offer,
                worker_diagnostic.as_ref(),
            )
        })
        .await?;
        match response {
            ControlFlow::Continue(response) => {
                Ok(connectrpc::Response::new(response).compress(false))
            }
            ControlFlow::Break(()) => Err(cancellation()),
        }
    }
}

/// The binding and the identity a page token resumes from; the first page has neither.
fn split_cursor<B>(cursor: Option<PageToken<B>>) -> (Option<B>, Option<String>) {
    match cursor {
        Some(cursor) => (Some(cursor.binding), Some(cursor.after)),
        None => (None, None),
    }
}

/// The encoded answer of one namespace page, projected from the metadata the journal reads.
fn encode_namespace_page<S: Store, V: VersionControl>(
    operations: &Operations<S, V>,
    page: &precision_journal::NamespaceMetadataPage<'_, '_, '_, precision_pass_host::PassContext>,
    fitter: PageFitter,
    source: NamespaceSource,
    budget: &mut PassBudget<'_>,
    checkpoint: &dyn Fn() -> Result<(), precision_journal::JournalError>,
) -> Result<ControlFlow<(), EncodedResponse<wire::ListNativeNamespacesResponse>>, ConnectError> {
    PageFitter::admit_projection::<wire::NativeNamespaceSummary>(page.len(), budget)?;
    let mut items = Vec::new();
    let mut identities = Vec::new();
    items.try_reserve_exact(page.len()).map_err(|source| {
        ConnectError::internal("native metadata page allocation refused").with_source(source)
    })?;
    identities.try_reserve_exact(page.len()).map_err(|source| {
        ConnectError::internal("native metadata cursor allocation refused").with_source(source)
    })?;
    let visited = page
        .visit(checkpoint, |metadata| {
            let ControlFlow::Continue(item) =
                NativeMetadataMapping::project(metadata, operations.bounds(), budget, checkpoint)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let identity =
                crate::mapping::admitted_identity(metadata.namespace().identity(), budget)?;
            items.push(item);
            identities.push(identity);
            Ok::<_, ConnectError>(ControlFlow::Continue(ControlFlow::<()>::Continue(())))
        })
        .map_err(|source| ErrorCodes::of(source.into()))?;
    let ControlFlow::Continue(visited) = visited else {
        return Ok(ControlFlow::Break(()));
    };
    if visited?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let response = NativeMetadataMapping::fit(
        fitter,
        items,
        identities,
        page.revision(),
        page.binding(),
        source,
        budget,
    )?;
    NativeMetadataMapping::encode(&response, fitter.encoding, budget).map(ControlFlow::Continue)
}

/// The positions a namespace page reads for a page of `requested` entries.
///
/// The journal reserves the storage of every position before it reads one.
/// A size above the default page bound, which only a lifted bound admits, is cut to one past the namespaces of the
/// catalogue: every namespace still fits and a last page is still told from a full one.
fn namespace_page_limit<S: Store, V: VersionControl>(
    operations: &Operations<S, V>,
    requested: usize,
) -> Result<ControlFlow<(), usize>, ConnectError> {
    if requested as u64 <= ResourceBound::PageEntries.metadata().default_limit() {
        return Ok(ControlFlow::Continue(requested));
    }
    let ControlFlow::Continue(usage) = operations.catalog_usage().map_err(ErrorCodes::of)? else {
        return Ok(ControlFlow::Break(()));
    };
    let held = usize::try_from(usage.namespaces).unwrap_or(usize::MAX);
    Ok(ControlFlow::Continue(requested.min(held.saturating_add(1))))
}

/// The journal kind of an evidence request, refused when the kind is not defined.
fn evidence_kind(
    message: &wire::ListNativeNamespaceEvidenceRequest,
) -> Result<EvidenceKind, ConnectError> {
    match message.kind.as_known() {
        Some(wire::NativeEvidenceKind::Read) => Ok(EvidenceKind::Read),
        Some(wire::NativeEvidenceKind::Reference) => Ok(EvidenceKind::Reference),
        Some(wire::NativeEvidenceKind::ReturnRead) => Ok(EvidenceKind::ReturnRead),
        Some(wire::NativeEvidenceKind::ReturnQuery) => Ok(EvidenceKind::ReturnQuery),
        Some(wire::NativeEvidenceKind::Refusal) => Ok(EvidenceKind::Refusal),
        _ => Err(ConnectError::new(
            ErrorCode::InvalidArgument,
            "the evidence kind is not defined",
        )),
    }
}

/// The ordinal a page token resumes after.
fn parse_ordinal(text: &str) -> Result<usize, ConnectError> {
    text.parse().map_err(|_| invalid_page_token())
}

/// The refusal of a page token this server did not issue for the listing it is presented to.
fn invalid_page_token() -> ConnectError {
    ConnectError::new(ErrorCode::InvalidArgument, "the page token is not valid")
}
