use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;

use connectrpc::{ConnectError, ErrorCode, RequestContext, ServiceRequest, ServiceResult};
use precision_contract::precision::analysis::v1::{
    AnalysisService, AnalyzeStaticResponse, AnalyzeStaticView, CompareDecodersResponse,
    DisassembleLinearRequest, DisassembleLinearResponse, GetLoadConfigurationResponse,
    GetTlsDirectoryResponse, InputRequest, ListExportsResponse, ListImportsResponse,
    ListRelocationsResponse, ListSectionsResponse, LoadInputRequest, LoadInputResponse,
    SectionRequest,
};
use precision_operations::{Operations, ReportLookup, ReportParameters};
use precision_store::Store;
use precision_version_control::VersionControl;

use super::api_state::ApiState;
use super::response_cap::response_cap;
use crate::attribution::AttributionHeaders;
use crate::errors::{ErrorCodes, RequestValidation};
use crate::mapping::{
    AnalysisMapping, ElementMapping, LinearPageBinding, NativePublicationMapping, PageFitter,
    PageSize, PageToken, QueryMapping, ResponseEncoding, StaticMapping,
};

/// The handlers of the operations on the inputs of the project.
#[derive(Debug)]
pub struct AnalysisHandlers<S: Store, V: VersionControl> {
    state: Arc<ApiState<S, V>>,
}

impl<S: Store, V: VersionControl> AnalysisHandlers<S, V> {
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
impl<S, V> AnalysisService for AnalysisHandlers<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    async fn analyze_static(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<
            '_,
            precision_contract::precision::analysis::v1::AnalyzeStaticRequest,
        >,
    ) -> ServiceResult<precision_contract::precision::analysis::v1::AnalyzeStaticResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let input = ElementMapping::input(&message.input)?;
        let entries: Vec<_> = message
            .entry_points
            .into_iter()
            .map(precision_binary_model::VirtualAddress::new)
            .collect();
        let summary = match message.view.as_known() {
            Some(
                AnalyzeStaticView::ANALYZE_STATIC_VIEW_UNSPECIFIED
                | AnalyzeStaticView::ANALYZE_STATIC_VIEW_FULL,
            ) => false,
            Some(AnalyzeStaticView::ANALYZE_STATIC_VIEW_SUMMARY) => true,
            None => {
                return Err(ConnectError::new(
                    ErrorCode::InvalidArgument,
                    "the report view is not defined",
                ));
            }
        };
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let minimum =
                    QueryMapping::minimum_string_characters(message.minimum_string_characters);
                let parameters = ReportParameters::builder()
                    .input(input)
                    .additional_entries(&entries)
                    .minimum_string_characters(minimum)
                    .build();
                if summary {
                    return Self::summary(operations, parameters, &message.input);
                }
                let analysis = operations
                    .analyze_static(input, &entries, minimum)
                    .map_err(ErrorCodes::of)?;
                Ok(analysis.map_continue(|analysis| {
                    StaticMapping::analysis(
                        analysis,
                        &message.input,
                        operations.primary_decoder_name(),
                    )
                }))
            })
            .await?;
        Ok(response.into())
    }

    async fn load_input(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, LoadInputRequest>,
    ) -> ServiceResult<LoadInputResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let who = AttributionHeaders::read(ctx.headers())?;
        let path = PathBuf::from(message.path);
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let loaded = operations.load_input(&path, &who).map_err(ErrorCodes::of)?;
                Ok(loaded.map_continue(|loaded| AnalysisMapping::loaded(loaded.image())))
            })
            .await?;
        Ok(response.into())
    }

    async fn list_sections(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, InputRequest>,
    ) -> ServiceResult<ListSectionsResponse> {
        let image = self.image_of(&request.to_owned_message()).await?;
        Ok(AnalysisMapping::sections(image.image()).into())
    }

    async fn list_imports(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, InputRequest>,
    ) -> ServiceResult<ListImportsResponse> {
        let image = self.image_of(&request.to_owned_message()).await?;
        Ok(AnalysisMapping::imports(image.image()).into())
    }

    async fn list_exports(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, InputRequest>,
    ) -> ServiceResult<ListExportsResponse> {
        let image = self.image_of(&request.to_owned_message()).await?;
        Ok(AnalysisMapping::exports(image.image()).into())
    }

    async fn list_relocations(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, InputRequest>,
    ) -> ServiceResult<ListRelocationsResponse> {
        let image = self.image_of(&request.to_owned_message()).await?;
        Ok(AnalysisMapping::relocations(image.image()).into())
    }

    async fn get_tls_directory(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, InputRequest>,
    ) -> ServiceResult<GetTlsDirectoryResponse> {
        let image = self.image_of(&request.to_owned_message()).await?;
        Ok(AnalysisMapping::tls(image.image()).into())
    }

    async fn get_load_configuration(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, InputRequest>,
    ) -> ServiceResult<GetLoadConfigurationResponse> {
        let image = self.image_of(&request.to_owned_message()).await?;
        Ok(AnalysisMapping::load_configuration(image.image()).into())
    }

    async fn disassemble_linear(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, DisassembleLinearRequest>,
    ) -> ServiceResult<DisassembleLinearResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let input = ElementMapping::input(&message.input)?;
        let cursor = PageToken::<LinearPageBinding>::read(&message.page_token)?;
        let limit = PageSize::coerce(message.page_size, self.state.operations().bounds())?;
        let fitter = PageFitter {
            limit,
            cap: response_cap(&self.state, message.max_page_bytes),
            encoding: ResponseEncoding::of(&ctx)?,
            item_field: "lines",
        };
        let section = message.section;
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let binding = LinearPageBinding::new(input, &section)?;
                let after = cursor
                    .map(|cursor| {
                        binding.accept(&cursor.binding)?;
                        QueryMapping::address_key(&cursor.after)
                    })
                    .transpose()?;
                let ControlFlow::Continue(page) = operations
                    .disassemble_linear(input, &section, after, limit)
                    .map_err(ErrorCodes::of)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let answer = operations
                    .project_query(|budget| {
                        fitter.fit_with_budget(
                            page.lines(),
                            &binding,
                            AnalysisMapping::instruction,
                            |line| line.address().get(),
                            |lines, refusals, next_page_token| DisassembleLinearResponse {
                                start_address: page.start().get(),
                                byte_count: page.byte_count(),
                                legend: AnalysisMapping::legend().into(),
                                lines,
                                refusals,
                                next_page_token,
                                ..Default::default()
                            },
                            budget,
                        )
                    })
                    .map_err(ErrorCodes::of)??;
                Ok(ControlFlow::Continue(answer))
            })
            .await?;
        Ok(response.into())
    }

    async fn compare_decoders(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, SectionRequest>,
    ) -> ServiceResult<CompareDecodersResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let input = ElementMapping::input(&message.input)?;
        let section = message.section;
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                operations
                    .compare_decoders_with(input, &section, AnalysisMapping::comparison)
                    .map_err(ErrorCodes::of)
            })
            .await?;
        Ok(response.into())
    }
}

impl<S, V> AnalysisHandlers<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    /// Runs or reuses the analysis and answers with its sizes.
    /// The citation of the stored report is added when its lookup answers.
    fn summary(
        operations: &Operations<S, V>,
        parameters: ReportParameters<'_>,
        input: &str,
    ) -> Result<ControlFlow<(), AnalyzeStaticResponse>, ConnectError> {
        let ControlFlow::Continue(result) = operations
            .analyze_static_cached(
                parameters.input,
                parameters.additional_entries,
                parameters.minimum_string_characters,
            )
            .map_err(ErrorCodes::of)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let mut response = StaticMapping::summary(
            result.report(),
            input,
            operations.primary_decoder_name(),
            NativePublicationMapping::cache(result.cache()),
        );
        let citation = match operations.stored_report_of(parameters, result) {
            Ok(ControlFlow::Continue(ReportLookup::Found(view))) => {
                Some(QueryMapping::citation(&view.report().stored().identity))
            }
            Ok(ControlFlow::Continue(ReportLookup::Missing | ReportLookup::Unattested(_))) => None,
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            // The citation is optional and the analysis has ended: it is answered without one.
            Err(error) => {
                tracing::warn!(
                    error = &error as &(dyn std::error::Error + 'static),
                    "the stored report of a summary cannot be cited"
                );
                None
            }
        };
        if let Some(summary) = response.summary.as_option_mut() {
            summary.stored_report = citation.into();
        }
        Ok(ControlFlow::Continue(response))
    }

    /// The loaded input a request about an input names.
    async fn image_of(
        &self,
        message: &InputRequest,
    ) -> Result<Arc<precision_operations::LoadedInput>, ConnectError> {
        RequestValidation::check(message)?;
        let input = ElementMapping::input(&message.input)?;
        self.state
            .blocking_stoppable(move |operations| operations.image(input).map_err(ErrorCodes::of))
            .await
    }
}
