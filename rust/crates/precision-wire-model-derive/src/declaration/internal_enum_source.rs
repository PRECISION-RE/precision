use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::{Container, Variant};
use serde_derive_internals::attr::TagType;
use syn::{DeriveInput, Ident, parse_quote};

use super::internal_source_variants::{InternalNames, InternalSourceVariants};
use super::source_model_contract::SourceModelContract;
use super::source_parameters;

pub(super) fn classify_failure(
    error_path: &TokenStream,
    tag_error: &Ident,
    classification: &[TokenStream],
    phantom: &TokenStream,
) -> TokenStream {
    quote! {
        match source {
            #error_path::Tag(source) => match source {
                ::precision_wire_model::TaggedSourceError::Tag { source } => match source {
                    #tag_error::Unknown { .. } | #tag_error::Ordinal { .. } | #tag_error::Shape(_) => ::precision_wire_model::SourceFailureClass::SemanticRejection,
                    #tag_error::Integer(source) => <u64 as ::precision_wire_model::SourceModel>::classify_source_failure(source),
                    #tag_error::Stopped | #tag_error::Projection(_) => ::precision_wire_model::SourceFailureClass::Operational,
                },
                ::precision_wire_model::TaggedSourceError::Missing { .. } | ::precision_wire_model::TaggedSourceError::Duplicate { .. }
                | ::precision_wire_model::TaggedSourceError::Shape(_) => ::precision_wire_model::SourceFailureClass::SemanticRejection,
                ::precision_wire_model::TaggedSourceError::Acquisition { .. } | ::precision_wire_model::TaggedSourceError::Projection { .. }
                | ::precision_wire_model::TaggedSourceError::UnreportedTypedFailure => ::precision_wire_model::SourceFailureClass::Operational,
            },
            #error_path::UnitElement => ::precision_wire_model::SourceFailureClass::SemanticRejection,
            #error_path::UnitTraversal(source) => source.classify(|never| match *never {}),
            #error_path::Unprepared(_) | #error_path::NormalizedNotObject | #error_path::Projection(_)
            | #error_path::UnreportedTypedFailure | #error_path::SelectedOrdinal { .. } => ::precision_wire_model::SourceFailureClass::Operational,
            #(#classification)*
            #phantom
        }
    }
}

pub(super) fn visit_failure_diagnostics(
    error_path: &TokenStream,
    tag_error: &Ident,
    traversal: &[TokenStream],
    phantom: &TokenStream,
) -> TokenStream {
    quote! {
        match source {
            #error_path::Tag(source) => source.visit_diagnostics(|source, visitor| match source {
                #tag_error::Integer(source) => <u64 as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics(source, visitor),
                #tag_error::Unknown { .. } | #tag_error::Ordinal { .. } | #tag_error::Shape(_)
                | #tag_error::Stopped | #tag_error::Projection(_) => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
            }, visitor),
            #error_path::UnitTraversal(source) => source.visit_diagnostics(|never, _| match *never {}, visitor),
            #error_path::UnitElement | #error_path::Unprepared(_) | #error_path::NormalizedNotObject | #error_path::Projection(_)
            | #error_path::UnreportedTypedFailure | #error_path::SelectedOrdinal { .. } => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
            #(#traversal)*
            #phantom
        }
    }
}

/// The executor's input type and the tagged acquisition that selects the payload.
pub(super) fn acquisition(contract: SourceModelContract, tag: &str) -> (TokenStream, TokenStream) {
    match contract {
        SourceModelContract::Direct => (
            quote! { ::precision_wire_model::StagedSource<'_> },
            quote! { ::precision_wire_model::acquire_tagged_source_with_state_in(context, capture, source.node(), #tag, (context, capture, &mut tag_failure), Self::decode_retaining, (context, &mut *state, visitor), Self::consume) },
        ),
        SourceModelContract::Buffered => (
            quote! { ::precision_wire_model::BufferedSource<'_> },
            quote! { ::precision_wire_model::with_buffered_tagged_source_with_state_in(context, capture, source, #tag, (context, capture, &mut tag_failure), Self::decode_retaining, (context, &mut *state, visitor), Self::consume) },
        ),
    }
}

/// The source model impl of the contract's entry point, which hands the input to the executor.
fn source_model_impl(
    contract: SourceModelContract,
    impl_generics: &syn::ImplGenerics<'_>,
    self_type: &TokenStream,
    where_clause: Option<&syn::WhereClause>,
    error_path: &TokenStream,
    executor_path: &TokenStream,
) -> TokenStream {
    match contract {
        SourceModelContract::Direct => quote! {
            impl #impl_generics ::precision_wire_model::SourceModel for #self_type #where_clause {
                type Error = #error_path;
                fn classify_source_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { #executor_path::classify_failure(source) }
                fn visit_source_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #executor_path::visit_failure_diagnostics(source, visitor) }
                const SOURCE_CONTRACT: ::precision_wire_model::SourceContract = ::precision_wire_model::SourceContract::Staged;
                fn with_source(_operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, _: ::precision_wire_model::SourceNode<'_>, _: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                    if ::precision_wire_model::projection_checkpoint().map_err(#error_path::Projection)?.is_break() {
                        return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
                    }
                    ::std::result::Result::Err(#error_path::Unprepared(::precision_wire_model::SourceStagingError::UnpreparedNode))
                }
                fn with_staged_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ModelProjectionError<Self::Error>>, source: ::precision_wire_model::StagedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ModelProjectionError<Self::Error>> {
                    // TODO: Admit child mapping and returned-result custody under the original context.
                    operation.with_child(|source| ::precision_wire_model::ModelProjectionError::Domain { source }, |child| #executor_path::convert(child, source, visitor).map(::std::ops::ControlFlow::Continue)).map(|outcome| match outcome { ::std::ops::ControlFlow::Continue(value) => value, ::std::ops::ControlFlow::Break(()) => ::precision_wire_model::Projection::Stopped })
                }
            }
        },
        SourceModelContract::Buffered => quote! {
            impl #impl_generics ::precision_wire_model::BufferedSourceModel for #self_type #where_clause {
                type Error = #error_path;
                fn classify_buffered_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { #executor_path::classify_failure(source) }
                fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #executor_path::visit_failure_diagnostics(source, visitor) }
                fn with_buffered_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::BufferedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> { #executor_path::convert(operation, source, visitor) }
            }
        },
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn internal_enum_source(
    input: &DeriveInput,
    container: &Container<'_>,
    variants: &[Variant<'_>],
    error: &Ident,
    contract: SourceModelContract,
) -> syn::Result<TokenStream> {
    let TagType::Internal { tag } = container.attrs.tag() else {
        return Err(syn::Error::new_spanned(
            input,
            "expected an internal tag declaration",
        ));
    };
    let name = &input.ident;
    let visibility = &input.vis;
    let envelope = format_ident!("__{}Envelope", error);
    let empty = format_ident!("{}Empty", envelope);
    let executor = format_ident!("__{}Executor", error);
    let execution = format_ident!("__{}Execution", error);
    let tag_error = format_ident!("{}Identifier", error);
    let error_path = source_parameters::error_path(error, &input.generics);
    let internal_names = InternalNames {
        error,
        error_path: &error_path,
        envelope: &envelope,
        fields_contract: contract,
    };
    let variants: Vec<_> = variants
        .iter()
        .filter(|variant| !variant.attrs.skip_deserializing())
        .collect();
    let count = variants.len();
    let mut generated = InternalSourceVariants::default();
    for (index, variant) in variants.into_iter().enumerate() {
        generated.push(container, &internal_names, index, variant)?;
    }
    let InternalSourceVariants {
        has_unit,
        declarations,
        mut failures,
        classification,
        diagnostic_traversal,
        names,
        ordinals,
        payloads,
        objects,
        mut predicates,
    } = generated;
    let unused = source_parameters::unused_parameters(&input.generics, &failures);
    let phantom_classification = if unused.is_empty() {
        TokenStream::new()
    } else {
        quote! { #error_path::Parameter(never, _) => match *never {}, }
    };
    if !unused.is_empty() {
        failures.push(source_parameters::phantom_variant(&unused));
    }
    predicates.extend(
        objects
            .iter()
            .map(|object| parse_quote!(#object: ::precision_wire_model::WireObject)),
    );
    let source_generics = source_parameters::source_bounds(&input.generics, predicates);
    let (impl_generics, type_generics, where_clause) = source_generics.split_for_impl();
    let executor_path = if input.generics.params.is_empty() {
        quote! { #executor }
    } else {
        quote! { #executor::#type_generics }
    };
    let error_generics = source_parameters::error_generics(&source_generics);
    let identifier_error =
        super::internal_source_identifier::identifier_error(&tag_error, visibility);
    let error_declaration = super::internal_source_error::internal_source_error(
        error,
        &tag_error,
        visibility,
        &error_generics,
        &failures,
    );
    let envelope_declaration =
        super::internal_source_envelope::internal_source_envelope(&envelope, &empty);
    let executor_declaration =
        source_parameters::payload_item(&syn::Visibility::Inherited, &executor, &input.generics);
    let decode = super::internal_source_identifier::decode_identifier(
        &tag_error, &names, &ordinals, count, contract,
    );
    let (source_input, acquire) = acquisition(contract, tag);
    let execution_declaration = super::internal_source_admission::declaration(&execution, has_unit);
    let admission = super::internal_source_admission::executor(
        &error_path,
        &tag_error,
        &execution,
        &source_input,
        has_unit,
    );
    let unit_helpers = has_unit.then(|| quote! {
        fn unit_element(state: &mut &mut #execution<#error_path>, _: ::precision_wire_model::SourceOccurrence<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::std::convert::Infallible> {
            state.nonempty = true;
            ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()))
        }
        fn unit_finish(_: &mut &mut #execution<#error_path>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<::std::convert::Infallible>> {
            ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)
        }
        fn unit_failed(state: &mut &mut #execution<#error_path>, source: ::precision_wire_model::ObjectModelError<::std::convert::Infallible>) {
            state.unit_failure = ::std::option::Option::Some(source);
        }
    });
    let self_type = quote! { #name #type_generics };
    let implementation = source_model_impl(
        contract,
        &impl_generics,
        &self_type,
        where_clause,
        &error_path,
        &executor_path,
    );
    let classify = classify_failure(
        &error_path,
        &tag_error,
        &classification,
        &phantom_classification,
    );
    let traverse = visit_failure_diagnostics(
        &error_path,
        &tag_error,
        &diagnostic_traversal,
        &phantom_classification,
    );
    Ok(quote! {
        #(#declarations)*
        #identifier_error
        #error_declaration
        #envelope_declaration
        #executor_declaration
        #execution_declaration
        impl #impl_generics #executor #type_generics #where_clause {
            fn classify_failure(source: &#error_path) -> ::precision_wire_model::SourceFailureClass {
                #classify
            }
            fn visit_failure_diagnostics(source: &mut #error_path, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #traverse }
            #decode
            #unit_helpers

            fn retain_failure(capture: &::precision_wire_model::TypedFailureCapture, state: &mut #execution<#error_path>, source: #error_path) {
                if capture.owns_stop() {
                    state.failure = ::std::option::Option::Some(source);
                    return;
                }
                state.failure = match capture.capture() {
                    ::std::result::Result::Ok(true) => ::std::option::Option::Some(source),
                    ::std::result::Result::Ok(false) => ::std::option::Option::None,
                    ::std::result::Result::Err(source) => ::std::option::Option::Some(#error_path::Projection(source)),
                };
            }

            fn consume<'payload>(capture: &::precision_wire_model::TypedFailureCapture, arguments: &mut (&::precision_wire_model::SourceContext<'_>, &mut #execution<#error_path>, &mut ::precision_wire_model::ModelVisitor<'_>), index: &usize, payload: ::precision_wire_model::BufferedSource<'payload>) -> ::std::ops::ControlFlow<()> {
                let (context, state, visitor) = arguments;
                let context = *context;
                let state = &mut **state;
                let visitor = &mut **visitor;
                let outcome = match *index {
                    #(#payloads)*
                    index => { state.failure = ::std::option::Option::Some(#error_path::SelectedOrdinal { index, variants: #count }); ::std::ops::ControlFlow::Break(()) }
                };
                if let ::std::option::Option::Some(source) = state.failure.take() {
                    Self::retain_failure(capture, state, source);
                }
                outcome
            }

            fn convert(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, #error_path>, source: #source_input, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, #error_path> {
                let context = operation.context();
                #admission
                let entered = ::std::cell::Cell::new(false);
                let projected = operation.with_local_construction(
                    bytes,
                    |capture| {
                        entered.set(true);
                        let mut state: #execution<#error_path> = #execution::builder().build();
                        Self::convert_captured(capture, (context, source, visitor, &mut state))
                            .map(::std::ops::ControlFlow::Continue)
                    },
                    |source| {
                        if entered.get() {
                            #error_path::Projection(source)
                        } else {
                            #error_path::Tag(::precision_wire_model::TaggedSourceError::Projection { source })
                        }
                    },
                    || #error_path::UnreportedTypedFailure,
                )?;
                ::std::result::Result::Ok(projected.continue_value().unwrap_or(::precision_wire_model::Projection::Stopped))
            }

            fn convert_captured(capture: &::precision_wire_model::TypedFailureCapture, (context, source, visitor, state): (&::precision_wire_model::SourceContext<'_>, #source_input, &mut ::precision_wire_model::ModelVisitor<'_>, &mut #execution<#error_path>)) -> ::std::result::Result<::precision_wire_model::Projection, #error_path> {
                let mut tag_failure = ::std::option::Option::None;
                let outcome = #acquire;
                if let ::std::option::Option::Some(source) = tag_failure {
                    return ::std::result::Result::Err(#error_path::Tag(::precision_wire_model::TaggedSourceError::Tag { source }));
                }
                let outcome = match state.failure.take() {
                    ::std::option::Option::Some(source) => ::std::result::Result::Err(source),
                    ::std::option::Option::None => outcome.map_err(#error_path::Tag),
                };
                if outcome.is_ok() && ::precision_wire_model::projection_checkpoint().map_err(#error_path::Projection)?.is_break() {
                    return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
                }
                outcome
            }
        }
        #implementation
    })
}
