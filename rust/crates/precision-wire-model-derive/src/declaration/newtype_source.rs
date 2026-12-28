use super::source_field_type::source_field_type;
use super::source_parameters;
use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::Field;
use syn::{DeriveInput, Ident, parse_quote};

pub(super) fn newtype_source(
    input: &DeriveInput,
    fields: &[Field<'_>],
    error_name: &Ident,
    transparent: bool,
    contract: super::source_model_contract::SourceModelContract,
) -> syn::Result<TokenStream> {
    let [field] = fields else {
        return Err(syn::Error::new_spanned(
            input,
            "transparent source requires one participating field",
        ));
    };
    // The only field of a newtype is its single use of every parameter, so a lifetime there borrows.
    if input.generics.lifetimes().next().is_some() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "borrowed source field requires a document borrow the owned source model does not provide",
        ));
    }
    let model = contract.field_model(source_field_type(field)?);
    let model_trait = contract.model_trait();
    let method = contract.method();
    let error_path = source_parameters::error_path(error_name, &input.generics);
    let classification = match contract {
        super::source_model_contract::SourceModelContract::Direct => quote! {
            fn classify_source_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass {
                match source {
                    #error_path::Field(source) => <#model as ::precision_wire_model::SourceModel>::classify_source_failure(source),
                }
            }
            fn visit_source_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                match source {
                    #error_path::Field(source) => <#model as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics(source, visitor),
                }
            }
        },
        super::source_model_contract::SourceModelContract::Buffered => quote! {
            fn classify_buffered_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass {
                match source {
                    #error_path::Field(source) => source.classify(<#model as ::precision_wire_model::SourceModel>::classify_source_failure),
                }
            }
            fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                match source {
                    #error_path::Field(source) => source.visit_diagnostics(<#model as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
                }
            }
        },
    };
    let missing_method = contract.missing_method();
    let source_input = contract.input();
    let source_generics = source_parameters::source_bounds(
        &input.generics,
        vec![parse_quote!(#model: ::precision_wire_model::SourceModel)],
    );
    let (source_implementation, source_arguments, source_conditions) =
        source_generics.split_for_impl();
    let error_generics = source_parameters::error_generics(&source_generics);
    let (error_implementation, _, error_conditions) = error_generics.split_for_impl();
    let (error_type, convert) = match contract {
        super::source_model_contract::SourceModelContract::Direct => (
            quote! { <#model as ::precision_wire_model::SourceModel>::Error },
            quote! { <#model as ::precision_wire_model::SourceModel>::with_source(child, source, visitor) },
        ),
        super::source_model_contract::SourceModelContract::Buffered => (
            quote! { ::precision_wire_model::ModelProjectionError<<#model as ::precision_wire_model::SourceModel>::Error> },
            quote! { <#model as ::precision_wire_model::SourceModel>::with_acquired_source(child, source, visitor) },
        ),
    };
    let prepared = match contract {
        super::source_model_contract::SourceModelContract::Direct => quote! {
            const SOURCE_CONTRACT: ::precision_wire_model::SourceContract = <#model as ::precision_wire_model::SourceModel>::SOURCE_CONTRACT;
            const INHERITS_BUFFERED_OPERATION: bool = <#model as ::precision_wire_model::SourceModel>::INHERITS_BUFFERED_OPERATION;
            fn with_staged_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ModelProjectionError<Self::Error>>, source: ::precision_wire_model::StagedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ModelProjectionError<Self::Error>> {
                operation.with_child(|source: ::precision_wire_model::ModelProjectionError<<#model as ::precision_wire_model::SourceModel>::Error>| source.map_domain(#error_path::Field), |child| <#model as ::precision_wire_model::SourceModel>::with_staged_source(child, source, visitor).map(::std::ops::ControlFlow::Continue)).map(|outcome| match outcome { ::std::ops::ControlFlow::Continue(value) => value, ::std::ops::ControlFlow::Break(()) => ::precision_wire_model::Projection::Stopped })
            }
            fn with_acquired_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ModelProjectionError<Self::Error>>, source: ::precision_wire_model::BufferedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ModelProjectionError<Self::Error>> {
                operation.with_child(|source: ::precision_wire_model::ModelProjectionError<<#model as ::precision_wire_model::SourceModel>::Error>| source.map_domain(#error_path::Field), |child| <#model as ::precision_wire_model::SourceModel>::with_acquired_source(child, source, visitor).map(::std::ops::ControlFlow::Continue)).map(|outcome| match outcome { ::std::ops::ControlFlow::Continue(value) => value, ::std::ops::ControlFlow::Break(()) => ::precision_wire_model::Projection::Stopped })
            }
        },
        super::source_model_contract::SourceModelContract::Buffered => quote! {},
    };
    let name = &input.ident;
    let visibility = &input.vis;
    let missing = if transparent {
        quote! { fn #missing_method() -> ::std::option::Option<&'static dyn ::precision_wire_model::WireValue> { <#model as ::precision_wire_model::SourceModel>::missing_value() } }
    } else {
        quote! {}
    };
    Ok(quote! {
        #[doc = concat!("Single-field source conversion failure for ", stringify!(#name), ".")]
        #[derive(::std::fmt::Debug, ::thiserror::Error)]
        #visibility enum #error_name #error_implementation #error_conditions {
            #[doc = "Original declared-field conversion cause."]
            #[error("single-field source validation failed")]
            Field(#[source] #error_type),
        }
        impl #source_implementation #model_trait for #name #source_arguments #source_conditions {
            type Error = #error_path;
            #classification
            #missing
            #prepared
            fn #method(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: #source_input, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                // TODO: Admit child mapping and returned-result custody under the original context.
                operation.with_child(#error_path::Field, |child| #convert.map(::std::ops::ControlFlow::Continue)).map(|outcome| match outcome { ::std::ops::ControlFlow::Continue(value) => value, ::std::ops::ControlFlow::Break(()) => ::precision_wire_model::Projection::Stopped })
            }
        }
    })
}
