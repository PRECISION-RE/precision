use std::ops::ControlFlow;
use std::sync::Arc;

use connectrpc::{ConnectError, ErrorCode, RequestContext, ServiceRequest, ServiceResult};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_contract::precision::location::v1::StagedAddress;
use precision_contract::precision::query::v1 as wire;
use precision_operations::{
    CodeError, CodeFunction, FunctionSearch, ReferenceEnd, ReferencePage, ReportParameters,
};
use precision_pass_host::PassBudget;
use precision_store::Store;
use precision_version_control::VersionControl;

use super::api_state::ApiState;
use super::response_cap::response_cap;
use crate::mapping::{
    AnalysisMapping, AnalysisRevisionMapping, CodeMapping, ElementMapping, PageFitter, PageSize,
    PageToken, QueryMapping, QueryPageBinding, ResponseEncoding,
};
use crate::{ErrorCodes, RequestValidation};

/// The handlers of the focused queries over one analysis view.
#[derive(Debug)]
pub struct QueryHandlers<S: Store, V: VersionControl> {
    state: Arc<ApiState<S, V>>,
}

impl<S: Store, V: VersionControl> QueryHandlers<S, V> {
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
impl<S, V> wire::QueryService for QueryHandlers<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    async fn list_functions(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ListFunctionsRequest>,
    ) -> ServiceResult<wire::ListFunctionsResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let input = ElementMapping::input(&message.input)?;
        let cursor = PageToken::<QueryPageBinding>::read(&message.page_token)?;
        let limit = PageSize::coerce(message.page_size, self.state.operations().bounds())?;
        let fitter = PageFitter {
            limit,
            cap: response_cap(&self.state, message.max_page_bytes),
            encoding: ResponseEncoding::of(&ctx)?,
            item_field: "functions",
        };
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let entries = entries(&message.entry_points);
                let minimum =
                    QueryMapping::minimum_string_characters(message.minimum_string_characters);
                let requested = message.name_filter.as_ref().map(QueryMapping::name_filter);
                let name = QueryMapping::text_filter(requested, operations.bounds())?;
                let parameters = ReportParameters::builder()
                    .input(input)
                    .additional_entries(&entries)
                    .minimum_string_characters(minimum)
                    .build();
                let ControlFlow::Continue(view) =
                    operations.query_view(parameters).map_err(ErrorCodes::of)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let (first, last) = QueryMapping::range(
                    view.image(),
                    message.first.as_option(),
                    message.last.as_option(),
                )?;
                let binding = QueryPageBinding::new(
                    "list-functions",
                    &(input, &entries, minimum, first, last, requested),
                    &view.report().stored().identity,
                    view.revision(),
                )?;
                let after = cursor
                    .map(|cursor| {
                        binding.accept(&cursor.binding)?;
                        QueryMapping::address_key(&cursor.after)
                    })
                    .transpose()?;
                let search = FunctionSearch::builder()
                    .maybe_first(first)
                    .maybe_last(last)
                    .maybe_name(name)
                    .build();
                let report = QueryMapping::citation(&view.report().stored().identity);
                let revision = AnalysisRevisionMapping::revision(view.revision());
                let answer = operations
                    .project_query(|budget| {
                        let page = view
                            .functions(&search, after, limit, budget)
                            .map_err(|stop| ErrorCodes::of(operations.query_stop(stop)))?;
                        fitter.fit_with_budget(
                            &page,
                            &binding,
                            QueryMapping::function,
                            |row| row.entry.get(),
                            |functions, refusals, next_page_token| wire::ListFunctionsResponse {
                                report: report.clone().into(),
                                revision: revision.clone().into(),
                                coverage: QueryMapping::partial_evidence().into(),
                                functions,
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

    async fn search_strings(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::SearchStringsRequest>,
    ) -> ServiceResult<wire::SearchStringsResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let input = ElementMapping::input(&message.input)?;
        let cursor = PageToken::<QueryPageBinding>::read(&message.page_token)?;
        let limit = PageSize::coerce(message.page_size, self.state.operations().bounds())?;
        let fitter = PageFitter {
            limit,
            cap: response_cap(&self.state, message.max_page_bytes),
            encoding: ResponseEncoding::of(&ctx)?,
            item_field: "strings",
        };
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let entries = entries(&message.entry_points);
                let minimum =
                    QueryMapping::minimum_string_characters(message.minimum_string_characters);
                let search = QueryMapping::string_search(&message, operations.bounds())?;
                let parameters = ReportParameters::builder()
                    .input(input)
                    .additional_entries(&entries)
                    .minimum_string_characters(minimum)
                    .build();
                let ControlFlow::Continue(view) =
                    operations.query_view(parameters).map_err(ErrorCodes::of)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let binding = QueryPageBinding::new(
                    "search-strings",
                    &(
                        input,
                        &entries,
                        minimum,
                        message
                            .text_filter
                            .as_ref()
                            .map(QueryMapping::string_filter),
                        message.encoding.to_i32(),
                    ),
                    &view.report().stored().identity,
                    view.revision(),
                )?;
                let after = cursor
                    .map(|cursor| {
                        binding.accept(&cursor.binding)?;
                        QueryMapping::string_key(&cursor.after)
                    })
                    .transpose()?;
                let report = QueryMapping::citation(&view.report().stored().identity);
                let revision = AnalysisRevisionMapping::revision(view.revision());
                let answer = operations
                    .project_query(|budget| {
                        let page = search
                            .matches(&view.report().stored().report, after, limit, budget)
                            .map_err(|stop| ErrorCodes::of(operations.query_stop(stop)))?;
                        fitter.fit_with_budget(
                            &page,
                            &binding,
                            QueryMapping::string_match,
                            |found| QueryMapping::string_key_text((found.address, found.encoding)),
                            |strings, refusals, next_page_token| wire::SearchStringsResponse {
                                report: report.clone().into(),
                                revision: revision.clone().into(),
                                coverage: QueryMapping::partial_evidence().into(),
                                strings,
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

    async fn references_to(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ReferencesRequest>,
    ) -> ServiceResult<wire::ReferencesResponse> {
        self.references(
            ctx,
            request.to_owned_message(),
            "references-to",
            ReferenceEnd::Destination,
        )
        .await
    }

    async fn references_from(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::ReferencesRequest>,
    ) -> ServiceResult<wire::ReferencesResponse> {
        self.references(
            ctx,
            request.to_owned_message(),
            "references-from",
            ReferenceEnd::Source,
        )
        .await
    }

    async fn disassemble_function(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::DisassembleFunctionRequest>,
    ) -> ServiceResult<wire::CodeResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let address = QueryMapping::address(message.address.as_option())?;
        let query = CodeQuery {
            operation: "disassemble-function",
            input: ElementMapping::input(&message.input)?,
            entries: entries(&message.entry_points),
            minimum: QueryMapping::minimum_string_characters(message.minimum_string_characters),
            page_size: message.page_size,
            page_token: message.page_token,
            max_page_bytes: message.max_page_bytes,
        };
        self.code(ctx, query, CodeSelection::Function(address))
            .await
    }

    async fn disassemble_range(
        &self,
        ctx: RequestContext,
        request: ServiceRequest<'_, wire::DisassembleRangeRequest>,
    ) -> ServiceResult<wire::CodeResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let query = CodeQuery {
            operation: "disassemble-range",
            input: ElementMapping::input(&message.input)?,
            entries: entries(&message.entry_points),
            minimum: QueryMapping::minimum_string_characters(message.minimum_string_characters),
            page_size: message.page_size,
            page_token: message.page_token,
            max_page_bytes: message.max_page_bytes,
        };
        let selection = CodeSelection::Range {
            first: message.first.as_option().cloned(),
            last: message.last.as_option().cloned(),
        };
        self.code(ctx, query, selection).await
    }

    async fn containing_function(
        &self,
        _ctx: RequestContext,
        request: ServiceRequest<'_, wire::ContainingFunctionRequest>,
    ) -> ServiceResult<wire::ContainingFunctionResponse> {
        let message = request.to_owned_message();
        RequestValidation::check(&message)?;
        let input = ElementMapping::input(&message.input)?;
        let address = QueryMapping::address(message.address.as_option())?;
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let entries = entries(&message.entry_points);
                let parameters = ReportParameters::builder()
                    .input(input)
                    .additional_entries(&entries)
                    .minimum_string_characters(QueryMapping::minimum_string_characters(
                        message.minimum_string_characters,
                    ))
                    .build();
                let ControlFlow::Continue(view) =
                    operations.query_view(parameters).map_err(ErrorCodes::of)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let report = QueryMapping::citation(&view.report().stored().identity);
                let revision = AnalysisRevisionMapping::revision(view.revision());
                let found = operations
                    .project_query(|budget| {
                        view.containing_functions(address, budget)
                            .map_err(|stop| ErrorCodes::of(operations.query_stop(stop)))
                    })
                    .map_err(ErrorCodes::of)??;
                Ok(ControlFlow::Continue(wire::ContainingFunctionResponse {
                    report: report.into(),
                    revision: revision.into(),
                    coverage: QueryMapping::partial_evidence().into(),
                    placement: QueryMapping::placement(found.placement).into(),
                    address: found.address.map(runtime_address).into(),
                    functions: found
                        .functions
                        .iter()
                        .map(QueryMapping::holding_function)
                        .collect(),
                    ..Default::default()
                }))
            })
            .await?;
        Ok(response.into())
    }
}

impl<S, V> QueryHandlers<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    /// One page of the references whose `end` is the address of the request.
    async fn references(
        &self,
        ctx: RequestContext,
        message: wire::ReferencesRequest,
        operation: &'static str,
        end: ReferenceEnd,
    ) -> ServiceResult<wire::ReferencesResponse> {
        RequestValidation::check(&message)?;
        let input = ElementMapping::input(&message.input)?;
        let address = QueryMapping::address(message.address.as_option())?;
        let cursor = PageToken::<QueryPageBinding>::read(&message.page_token)?;
        let limit = PageSize::coerce(message.page_size, self.state.operations().bounds())?;
        let fitter = PageFitter {
            limit,
            cap: response_cap(&self.state, message.max_page_bytes),
            encoding: ResponseEncoding::of(&ctx)?,
            item_field: "references",
        };
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let entries = entries(&message.entry_points);
                let minimum =
                    QueryMapping::minimum_string_characters(message.minimum_string_characters);
                let parameters = ReportParameters::builder()
                    .input(input)
                    .additional_entries(&entries)
                    .minimum_string_characters(minimum)
                    .build();
                let ControlFlow::Continue(view) =
                    operations.query_view(parameters).map_err(ErrorCodes::of)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let binding = QueryPageBinding::new(
                    operation,
                    &(input, &entries, minimum, address),
                    &view.report().stored().identity,
                    view.revision(),
                )?;
                let after = cursor
                    .map(|cursor| {
                        binding.accept(&cursor.binding)?;
                        QueryMapping::reference_key(&cursor.after)
                    })
                    .transpose()?;
                let report = QueryMapping::citation(&view.report().stored().identity);
                let revision = AnalysisRevisionMapping::revision(view.revision());
                let answer = operations
                    .project_query(|budget| {
                        let page = ReferencePage::builder()
                            .address(address)
                            .end(end)
                            .maybe_after(after)
                            .limit(limit)
                            .build();
                        let found = view
                            .references(page, budget)
                            .map_err(|stop| ErrorCodes::of(operations.query_stop(stop)))?;
                        let queried = found.address.map(runtime_address);
                        fitter.fit_with_budget(
                            &found.rows,
                            &binding,
                            QueryMapping::reference,
                            |row| QueryMapping::reference_key_text((row.source, row.destination)),
                            |references, refusals, next_page_token| wire::ReferencesResponse {
                                report: report.clone().into(),
                                revision: revision.clone().into(),
                                coverage: QueryMapping::partial_evidence().into(),
                                placement: QueryMapping::placement(found.placement).into(),
                                address: queried.clone().into(),
                                source_standing: QueryMapping::instruction_standing(
                                    found.source_standing,
                                )
                                .into(),
                                references,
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
}

/// What the two code views ask in common.
struct CodeQuery {
    operation: &'static str,
    input: InputIdentity,
    entries: Vec<VirtualAddress>,
    minimum: u32,
    page_size: i32,
    page_token: String,
    max_page_bytes: Option<u64>,
}

/// Which code a view shows.
enum CodeSelection {
    Function(StageAddress),
    Range {
        first: Option<wire::QueriedAddress>,
        last: Option<wire::QueriedAddress>,
    },
}

impl<S, V> QueryHandlers<S, V>
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    /// One page of the code of a function or of a range.
    async fn code(
        &self,
        ctx: RequestContext,
        query: CodeQuery,
        selection: CodeSelection,
    ) -> ServiceResult<wire::CodeResponse> {
        let cursor = PageToken::<QueryPageBinding>::read(&query.page_token)?;
        let limit = PageSize::coerce(query.page_size, self.state.operations().bounds())?;
        let fitter = PageFitter {
            limit,
            cap: response_cap(&self.state, query.max_page_bytes),
            encoding: ResponseEncoding::of(&ctx)?,
            item_field: "lines",
        };
        let response = self
            .state
            .blocking_stoppable(move |operations| {
                let parameters = ReportParameters::builder()
                    .input(query.input)
                    .additional_entries(&query.entries)
                    .minimum_string_characters(query.minimum)
                    .build();
                let ControlFlow::Continue(view) =
                    operations.query_view(parameters).map_err(ErrorCodes::of)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let (address, range) = match &selection {
                    CodeSelection::Function(address) => (Some(*address), None),
                    CodeSelection::Range { first, last } => {
                        let (first, last) =
                            QueryMapping::range(view.image(), first.as_ref(), last.as_ref())?;
                        (None, first.zip(last))
                    }
                };
                let binding = QueryPageBinding::new(
                    query.operation,
                    &(query.input, &query.entries, query.minimum, address, range),
                    &view.report().stored().identity,
                    view.revision(),
                )?;
                let after = cursor
                    .map(|cursor| {
                        binding.accept(&cursor.binding)?;
                        QueryMapping::address_key(&cursor.after)
                    })
                    .transpose()?;
                let report = QueryMapping::citation(&view.report().stored().identity);
                let revision = AnalysisRevisionMapping::revision(view.revision());
                let answer = operations
                    .project_query(|budget| {
                        let listing = match (address, range) {
                            (Some(address), _) => view.function_code(address, after, limit, budget),
                            (None, Some((first, last))) => {
                                view.range_code(first, last, after, limit, budget)
                            }
                            (None, None) => {
                                return Err(ConnectError::new(
                                    ErrorCode::InvalidArgument,
                                    "the range needs its first and its last address",
                                ));
                            }
                        }
                        .map_err(|refused| {
                            ErrorCodes::of(match refused {
                                CodeError::Refused(refused) => refused.into(),
                                CodeError::Stopped(stop) => operations.query_stop(stop),
                            })
                        })?;
                        let header = header(listing.function.as_ref(), budget)?;
                        fitter.fit_with_budget(
                            &listing.lines,
                            &binding,
                            CodeMapping::line,
                            |line| line.instruction.address().get(),
                            |lines, refusals, next_page_token| wire::CodeResponse {
                                report: report.clone().into(),
                                revision: revision.clone().into(),
                                coverage: QueryMapping::partial_evidence().into(),
                                legend: AnalysisMapping::legend().into(),
                                placement: header.placement.into(),
                                address: header.address.clone().into(),
                                function: header.function.clone().into(),
                                containing_functions: header.containing_functions.clone(),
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
}

/// What a page of a function view says of its function.
#[derive(Default)]
struct CodeHeader {
    placement: wire::AddressPlacement,
    address: Option<StagedAddress>,
    function: Option<wire::Function>,
    containing_functions: Vec<u64>,
}

/// The function part of a page, its row charged to the page budget.
fn header(
    function: Option<&CodeFunction>,
    budget: &mut PassBudget<'_>,
) -> Result<CodeHeader, ConnectError> {
    let Some(found) = function else {
        return Ok(CodeHeader::default());
    };
    Ok(CodeHeader {
        placement: QueryMapping::placement(found.placement),
        address: Some(runtime_address(found.address)),
        function: Some(QueryMapping::function(&found.function, budget)?),
        containing_functions: found.holding.iter().map(|entry| entry.get()).collect(),
    })
}

/// The additional entries of a request.
fn entries(requested: &[u64]) -> Vec<VirtualAddress> {
    requested.iter().copied().map(VirtualAddress::new).collect()
}

/// The wire form of a runtime address.
fn runtime_address(address: VirtualAddress) -> StagedAddress {
    QueryMapping::staged(StageAddress::RuntimeImage(address))
}
