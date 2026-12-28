use super::adjacent_enum_source::{tag_selection, unknown_member};
use super::adjacent_selection_walk::{selection_declarations, selection_walk};
use super::adjacent_source_constants::ADJACENT_SEQUENCE_FIELDS;
use super::adjacent_source_variants::{AdjacentNames, AdjacentSourceVariants};
use super::attribute_capability::attribute_capability;
use super::source_model_contract::SourceModelContract;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::{Container, Style, Variant};
use serde_derive_internals::attr::TagType;
use syn::{DeriveInput, Generics, Ident};

/// The names of one contract's constructed adjacent declaration.
///
/// Both contracts expand in one module, so every generated name derives from the contract's own error ident.
struct Names {
    error: Ident,
    error_path: TokenStream,
    tag_error: Ident,
    tag_model: Ident,
    executor: Ident,
    operation: Ident,
    selection: Ident,
    envelope: Ident,
}

impl Names {
    fn new(error: &Ident) -> Self {
        Self {
            error: error.clone(),
            error_path: quote! { #error },
            tag_error: format_ident!("{}Tag", error),
            tag_model: format_ident!("__{}TagModel", error),
            executor: format_ident!("__{}Executor", error),
            operation: format_ident!("__{}Operation", error),
            selection: format_ident!("__{}Selection", error),
            envelope: format_ident!("__{}Envelope", error),
        }
    }
}

/// The construction and the missing-content arms of the newtype variants, by input index.
struct VariantArms {
    constructions: Vec<TokenStream>,
    missing: Vec<TokenStream>,
}

/// Typed construction of an adjacently tagged enum of newtype variants, through one contract.
///
/// The selection is the shared walk of the declaration: the tag and the content are selected in either order,
/// and a duplicate member is refused. The selected payload is constructed once, after the walk has completed.
pub(super) fn adjacent_constructed_source(
    input: &DeriveInput,
    container: &Container<'_>,
    variants: &[Variant<'_>],
    error: &Ident,
    contract: SourceModelContract,
) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "constructed source declarations are not covered for generic declarations",
        ));
    }
    let TagType::Adjacent { tag, content } = container.attrs.tag() else {
        return Err(syn::Error::new_spanned(
            input,
            "expected an adjacent declaration",
        ));
    };
    let variants: Vec<&Variant<'_>> = variants
        .iter()
        .filter(|variant| !variant.attrs.skip_deserializing())
        .collect();
    let names = Names::new(error);
    let mut generated = AdjacentSourceVariants::default();
    let arms = variant_arms(input, container, &variants, &names, &mut generated)?;
    let tag_declaration = super::adjacent_tag_source::adjacent_tag_source(
        &names.tag_model,
        &names.tag_error,
        &input.vis,
        &variants,
    );
    let error_declaration = super::adjacent_source_error::adjacent_source_error(
        error,
        &names.tag_error,
        &input.vis,
        &Generics::default(),
        &generated.errors,
    );
    let executor = executor_impl(
        &input.ident,
        &names,
        &variants,
        &ExecutorInputs {
            tag,
            content,
            denied: container.attrs.deny_unknown_fields(),
            arms: &arms,
        },
    );
    let classify = super::adjacent_enum_source::classify_failure(
        &names.error_path,
        &names.tag_model,
        &generated.classification,
        &TokenStream::new(),
    );
    let traverse = super::adjacent_enum_source::visit_failure_diagnostics(
        &names.error_path,
        &names.tag_model,
        &generated.diagnostic_traversal,
        &TokenStream::new(),
    );
    let impls = contract_impls(&input.ident, &names, contract, &classify, &traverse);
    Ok(quote! {
        #tag_declaration
        #error_declaration
        #executor
        #impls
    })
}

/// The construction and missing arms of every newtype variant; other variant forms are refused.
fn variant_arms(
    input: &DeriveInput,
    container: &Container<'_>,
    variants: &[&Variant<'_>],
    names: &Names,
    generated: &mut AdjacentSourceVariants,
) -> syn::Result<VariantArms> {
    let name = &input.ident;
    let adjacent = AdjacentNames {
        error: &names.error,
        error_path: &names.error_path,
        envelope: &names.envelope,
    };
    let operation = &names.operation;
    let error_path = &names.error_path;
    let mut constructions = Vec::with_capacity(variants.len());
    let mut missing = Vec::with_capacity(variants.len());
    for (index, variant) in variants.iter().copied().enumerate() {
        if !matches!(variant.style, Style::Newtype) {
            return Err(syn::Error::new_spanned(
                variant.original,
                "constructed adjacent enum covers newtype variants only",
            ));
        }
        attribute_capability(&variant.original.attrs, &["rename", "skip_deserializing"])?;
        let (model, direct_error, buffered_error) =
            generated.model(container, &adjacent, index, variant)?;
        let (direct_failure, buffered_failure) =
            generated.payload_failures(&variant.ident, index, &direct_error, &buffered_error);
        generated.classification.push(quote! {
            #error_path::#direct_failure(source) => source.classify(<#model as ::precision_wire_model::SourceModel>::classify_source_failure),
            #error_path::#buffered_failure(source) => source.classify(<::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::classify_source_failure),
        });
        generated.diagnostic_traversal.push(quote! {
            #error_path::#direct_failure(source) => source.visit_diagnostics(<#model as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
            #error_path::#buffered_failure(source) => source.visit_diagnostics(<::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
        });
        let ident = &variant.ident;
        constructions.push(quote! {
            #index => match operation {
                #operation::Direct => ::precision_wire_model::construct_model_value::<#model, _>(context, &occurrence)
                    .map(|value| value.map_continue(#name::#ident)).map_err(#error_path::#direct_failure),
                #operation::Inherited => ::precision_wire_model::construct_model_value::<::precision_wire_model::Buffered<#model>, _>(context, &occurrence)
                    .map(|value| value.map_continue(#name::#ident)).map_err(#error_path::#buffered_failure),
                #operation::Owned => {
                    let ::std::ops::ControlFlow::Continue(owned) = ::precision_wire_model::OwnedSource::new(context, &occurrence).map_err(#error_path::Projection)? else { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); };
                    owned.construct_model::<#model>()
                        .map(|value| value.map_continue(#name::#ident)).map_err(#error_path::#buffered_failure)
                },
            },
        });
        missing.push(quote! {
            #index => {
                let value = if buffered {
                    <::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceConstruction>::construct_missing()
                } else {
                    <#model as ::precision_wire_model::SourceConstruction>::construct_missing()
                };
                let value = value.ok_or(#error_path::MissingContent)?;
                ::std::result::Result::Ok(#name::#ident(value))
            }
        });
    }
    Ok(VariantArms {
        constructions,
        missing,
    })
}

/// The declarations the executor's tag, content, deny and arms come from.
struct ExecutorInputs<'a> {
    tag: &'a str,
    content: &'a str,
    denied: bool,
    arms: &'a VariantArms,
}

/// The executor: the shared selection, the tag selection, the variant constructions and the construction strategy.
fn executor_impl(
    name: &Ident,
    names: &Names,
    variants: &[&Variant<'_>],
    inputs: &ExecutorInputs<'_>,
) -> TokenStream {
    let error_path = &names.error_path;
    let executor = &names.executor;
    let operation = &names.operation;
    let selection = &names.selection;
    let declarations = selection_declarations(operation, selection);
    let tag_select = tag_selection(error_path, &names.tag_model, variants);
    let unknown = unknown_member(error_path, inputs.denied);
    let walk = selection_walk(
        error_path,
        operation,
        selection,
        inputs.tag,
        inputs.content,
        &unknown,
    );
    let convert = convert_fn(name, names);
    let constructions = &inputs.arms.constructions;
    let missing = &inputs.arms.missing;
    let field_count = ADJACENT_SEQUENCE_FIELDS;
    quote! {
        #declarations
        struct #executor;
        impl #executor {
            const SEQUENCE_FIELDS: usize = #field_count;
            #tag_select
            #walk
            fn construct(context: &::precision_wire_model::SourceContext<'_>, index: usize, occurrence: ::precision_wire_model::SourceOccurrence<'_>, operation: #operation) -> ::std::result::Result<::std::ops::ControlFlow<(), #name>, #error_path> {
                match index { #(#constructions)* _ => ::std::result::Result::Err(#error_path::TagDelivery) }
            }
            fn missing(index: usize, buffered: bool) -> ::std::result::Result<#name, #error_path> {
                match index { #(#missing)* _ => ::std::result::Result::Err(#error_path::TagDelivery) }
            }
            #convert
        }
    }
}

/// The construction strategy of the shared selection: the selected payload is constructed once, after the walk.
fn convert_fn(name: &Ident, names: &Names) -> TokenStream {
    let error_path = &names.error_path;
    let selection = &names.selection;
    let value = quote! { ::std::ops::ControlFlow<(), #name> };
    let reply = quote! { ::std::result::Result<#value, #error_path> };
    let boundary_reply = quote! {
        ::std::result::Result<#value, ::precision_wire_model::TypedFailureBoundaryError<#error_path>>
    };
    quote! {
        fn convert(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, #error_path>, source: ::precision_wire_model::SourceNode<'_>, buffered: bool) -> #reply {
            let context = operation.context();
            if ::precision_wire_model::projection_checkpoint().map_err(#error_path::Projection)?.is_break() { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
            let construct = move |capture: &::precision_wire_model::TypedFailureCapture| -> #reply {
                match Self::convert_selected(context, source, buffered) {
                    ::std::result::Result::Err(original) => match capture.capture() {
                        ::std::result::Result::Ok(true) => ::std::result::Result::Err(original),
                        ::std::result::Result::Ok(false) => ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                        ::std::result::Result::Err(source) => {
                            #[allow(clippy::drop_non_drop, reason = "a generated type may own a destructor or none")]
                            drop(original);
                            ::std::result::Result::Err(#error_path::Projection(source))
                        }
                    },
                    ::std::result::Result::Ok(outcome) => ::std::result::Result::Ok(outcome),
                }
            };
            // The admission reply is consumed before construction starts. During construction
            // one owned grant stays here until the checked operation receives its typed result.
            let carrier = ::precision_wire_model::checked_workspace_size(0, &[
                ::std::mem::size_of::<&::precision_wire_model::ModelOperation<'_, '_, '_, #error_path>>(),
                ::std::mem::size_of_val(&construct),
            ]).map_err(#error_path::Projection)?;
            let admission = ::precision_wire_model::checked_workspace_size(carrier, &[
                ::std::mem::size_of::<::std::result::Result<::precision_wire_model::ScratchGrant<'_>, ::precision_wire_model::ScratchRefusal>>(),
            ]).map_err(#error_path::Projection)?;
            // The selected occurrence moves into construction before its answer is
            // known. The boundary receives that same answer after construction.
            let selected_reply = ::std::mem::size_of::<::std::result::Result<::std::option::Option<#selection<'_>>, #error_path>>()
                + ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::ProjectionError>>();
            let captured_reply = ::std::mem::size_of::<#reply>()
                + ::std::mem::size_of::<::std::result::Result<bool, ::precision_wire_model::ProjectionError>>();
            let reply = selected_reply.max(captured_reply).max(::std::mem::size_of::<#boundary_reply>());
            let conversion = ::precision_wire_model::checked_workspace_size(carrier, &[
                ::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, ::precision_wire_model::SourceNode<'_>, bool)>(),
                ::std::mem::size_of::<::precision_wire_model::ScratchGrant<'_>>(),
                ::std::mem::size_of::<::precision_wire_model::TypedFailureCapture>(),
                reply,
            ]).map_err(#error_path::Projection)?;
            let memory = operation.context().reserve(1, admission.max(conversion));
            if ::precision_wire_model::projection_checkpoint().map_err(#error_path::Projection)?.is_break() { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
            let memory = memory.map_err(|source| #error_path::Projection(source.into()))?;
            let outcome = ::precision_wire_model::with_typed_failure_scope(construct).map_err(|error| match error {
                ::precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
                ::precision_wire_model::TypedFailureBoundaryError::Unreported => #error_path::UnreportedTypedFailure,
            });
            let outcome = match outcome {
                ::std::result::Result::Err(source) => operation.fail(source).map(|_| ::std::ops::ControlFlow::Break(())),
                outcome => outcome,
            };
            drop(memory);
            if outcome.is_ok() && ::precision_wire_model::projection_checkpoint().map_err(#error_path::Projection)?.is_break() { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
            outcome
        }

        fn convert_selected(context: &::precision_wire_model::SourceContext<'_>, source: ::precision_wire_model::SourceNode<'_>, buffered: bool) -> ::std::result::Result<::std::ops::ControlFlow<(), #name>, #error_path> {
            let buffered = buffered || source.buffered_container_consumption_in(context).is_some();
            match Self::select(context, source, buffered)? {
                ::std::option::Option::None => ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                ::std::option::Option::Some(#selection { index, payload: ::std::option::Option::Some((occurrence, operation)) }) => Self::construct(context, index, occurrence, operation),
                ::std::option::Option::Some(#selection { index, payload: ::std::option::Option::None }) => Self::missing(index, buffered).map(::std::ops::ControlFlow::Continue),
            }
        }
    }
}

/// The construction and projection impls of one contract, over the executor's conversion.
fn contract_impls(
    name: &Ident,
    names: &Names,
    contract: SourceModelContract,
    classify: &TokenStream,
    traverse: &TokenStream,
) -> TokenStream {
    let error_path = &names.error_path;
    let executor = &names.executor;
    if matches!(contract, SourceModelContract::Buffered) {
        return quote! {
            impl ::precision_wire_model::BufferedSourceConstruction for #name {
                type Value = Self;

                fn construct_buffered(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, #error_path>, source: ::precision_wire_model::BufferedSource<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, #error_path> {
                    #executor::convert(operation, source.node(), true)
                }
            }
            impl ::precision_wire_model::BufferedSourceModel for #name {
                type Error = #error_path;
                fn classify_buffered_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { #classify }
                fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #traverse }

                fn with_buffered_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::BufferedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                    let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::BufferedSourceConstruction>::construct_buffered(operation, source)? else { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); };
                    ::std::result::Result::Ok(visitor(&value).into())
                }
            }
        };
    }
    quote! {
        impl ::precision_wire_model::SourceConstruction for #name {
            type Value = Self;

            fn construct_direct(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, #error_path>, source: ::precision_wire_model::SourceNode<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, #error_path> {
                #executor::convert(operation, source, false)
            }
        }
        impl ::precision_wire_model::SourceModel for #name {
            type Error = #error_path;
            fn classify_source_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { #classify }
            fn visit_source_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #traverse }

            fn with_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::SourceNode<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::SourceConstruction>::construct_direct(operation, source)? else { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); };
                ::std::result::Result::Ok(visitor(&value).into())
            }
        }
    }
}
