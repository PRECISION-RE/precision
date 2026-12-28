use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::Field;
use syn::{DeriveInput, Ident};

use super::source_field_type::source_field_type;

/// Typed construction of a single-field tuple declaration from its inner model.
///
/// The inner model constructs the field value, the declaration wraps it, and the projection is the
/// projection of the wrapped value.
#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn newtype_constructed_source(
    input: &DeriveInput,
    fields: &[Field<'_>],
    error_name: &Ident,
) -> syn::Result<TokenStream> {
    let [field] = fields else {
        return Err(syn::Error::new_spanned(
            input,
            "constructed newtype source requires one participating field",
        ));
    };
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "constructed source declarations are not covered for generic declarations",
        ));
    }
    let name = &input.ident;
    let visibility = &input.vis;
    let model = source_field_type(field)?;
    // A transparent declaration with a named field wraps the value in that field.
    let wrap = if let Some(member) = &field.original.ident {
        quote! { |value| Self { #member: value } }
    } else {
        quote! { Self }
    };
    Ok(quote! {
        #[doc = concat!("Single-field source conversion failure for ", stringify!(#name), ".")]
        #[derive(::std::fmt::Debug, ::thiserror::Error)]
        #visibility enum #error_name {
            #[doc = "Original source projection protocol failure."]
            #[error("single-field source projection failed")]
            Projection(#[source] ::precision_wire_model::ProjectionError),
            #[doc = "Original declared-field conversion cause."]
            #[error("single-field source validation failed")]
            Field(#[source] <#model as ::precision_wire_model::SourceModel>::Error),
        }
        impl ::precision_wire_model::SourceConstruction for #name {
            type Value = Self;

            fn construct_direct(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, <Self as ::precision_wire_model::SourceModel>::Error>, source: ::precision_wire_model::SourceNode<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, <Self as ::precision_wire_model::SourceModel>::Error> {
                if ::precision_wire_model::projection_checkpoint().map_err(#error_name::Projection)?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                // TODO: Admit child mapping and returned-result custody under the original context.
                let value = operation.with_child(#error_name::Field, |child| <#model as ::precision_wire_model::SourceConstruction>::construct_direct(child, source))?;
                if ::precision_wire_model::projection_checkpoint().map_err(#error_name::Projection)?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                ::std::result::Result::Ok(value.map_continue(#wrap))
            }

            fn construct_acquired(
                operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ModelProjectionError<<Self as ::precision_wire_model::SourceModel>::Error>>,
                source: ::precision_wire_model::BufferedSource<'_>,
            ) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, ::precision_wire_model::ModelProjectionError<<Self as ::precision_wire_model::SourceModel>::Error>> {
                if ::precision_wire_model::model_projection_checkpoint::<#error_name>()?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                type FieldFailure = ::precision_wire_model::ModelProjectionError<<#model as ::precision_wire_model::SourceModel>::Error>;
                type Failure = ::precision_wire_model::ModelProjectionError<#error_name>;
                type Value = <#model as ::precision_wire_model::SourceConstruction>::Value;
                type ConstructedValue = ::std::ops::ControlFlow<(), Value>;
                let bytes = ::precision_wire_model::checked_workspace_size(0, &[
                    ::std::mem::size_of::<(&::precision_wire_model::ModelOperation<'_, '_, '_, Failure>, ::precision_wire_model::BufferedSource<'_>)>(),
                    ::std::mem::size_of::<::std::option::Option<FieldFailure>>(),
                    ::std::mem::size_of::<::std::result::Result<ConstructedValue, FieldFailure>>(),
                    ::std::mem::size_of::<::std::result::Result<ConstructedValue, Failure>>(),
                    ::std::mem::size_of::<::std::option::Option<::std::result::Result<ConstructedValue, Failure>>>(),
                    ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ConstructedValue>, Failure>>(),
                ])?;
                let constructed = operation.context().with_local_scratch(bytes, || operation.with_child(
                    |source: ::precision_wire_model::ModelProjectionError<<#model as ::precision_wire_model::SourceModel>::Error>| source.map_domain(#error_name::Field),
                    |child| <#model as ::precision_wire_model::SourceConstruction>::construct_acquired(child, source),
                ), Failure::from)?;
                ::std::result::Result::Ok(
                    constructed.continue_value().unwrap_or(::std::ops::ControlFlow::Break(())).map_continue(#wrap)
                )
            }
        }
        impl ::precision_wire_model::SourceModel for #name {
            type Error = #error_name;
            const INHERITS_BUFFERED_OPERATION: bool = <#model as ::precision_wire_model::SourceModel>::INHERITS_BUFFERED_OPERATION;
            fn classify_source_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass {
                match source {
                    #error_name::Projection(_) => ::precision_wire_model::SourceFailureClass::Operational,
                    #error_name::Field(source) => <#model as ::precision_wire_model::SourceModel>::classify_source_failure(source),
                }
            }
            fn visit_source_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                match source {
                    #error_name::Projection(_) => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
                    #error_name::Field(source) => <#model as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics(source, visitor),
                }
            }
            fn with_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::SourceNode<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::SourceConstruction>::construct_direct(operation, source)? else { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); };
                ::std::result::Result::Ok(visitor(&value).into())
            }

            fn with_acquired_source(
                operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ModelProjectionError<Self::Error>>,
                source: ::precision_wire_model::BufferedSource<'_>,
                visitor: &mut ::precision_wire_model::ModelVisitor<'_>,
            ) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ModelProjectionError<Self::Error>> {
                let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::SourceConstruction>::construct_acquired(operation, source)? else {
                    return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
                };
                ::std::result::Result::Ok(visitor(&value).into())
            }
        }
    })
}

/// Typed buffered construction of a single-field declaration from its inner buffered model.
pub(super) fn newtype_constructed_buffered(
    input: &DeriveInput,
    fields: &[Field<'_>],
    error_name: &Ident,
) -> syn::Result<TokenStream> {
    let [field] = fields else {
        return Err(syn::Error::new_spanned(
            input,
            "constructed newtype source requires one participating field",
        ));
    };
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "constructed source declarations are not covered for generic declarations",
        ));
    }
    let name = &input.ident;
    let visibility = &input.vis;
    let model = source_field_type(field)?;
    let wrap = if let Some(member) = &field.original.ident {
        quote! { |value| Self { #member: value } }
    } else {
        quote! { Self }
    };
    Ok(quote! {
        #[doc = concat!("Single-field buffered source conversion failure for ", stringify!(#name), ".")]
        #[derive(::std::fmt::Debug, ::thiserror::Error)]
        #visibility enum #error_name {
            #[doc = "Original source projection protocol failure."]
            #[error("single-field buffered source projection failed")]
            Projection(#[source] ::precision_wire_model::ProjectionError),
            #[doc = "Original declared-field conversion cause."]
            #[error("single-field source validation failed")]
            Field(#[source] ::precision_wire_model::ModelProjectionError<<#model as ::precision_wire_model::BufferedSourceModel>::Error>),
        }
        impl ::precision_wire_model::BufferedSourceConstruction for #name {
            type Value = Self;

            fn construct_buffered(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, <Self as ::precision_wire_model::BufferedSourceModel>::Error>, source: ::precision_wire_model::BufferedSource<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, <Self as ::precision_wire_model::BufferedSourceModel>::Error> {
                if ::precision_wire_model::projection_checkpoint().map_err(#error_name::Projection)?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                // TODO: Admit child mapping and returned-result custody under the original context.
                let value = operation.with_child(|source| #error_name::Field(::precision_wire_model::ModelProjectionError::Domain { source }), |child| <#model as ::precision_wire_model::BufferedSourceConstruction>::construct_buffered(child, source))?;
                if ::precision_wire_model::projection_checkpoint().map_err(#error_name::Projection)?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                ::std::result::Result::Ok(value.map_continue(#wrap))
            }
        }
        impl ::precision_wire_model::BufferedSourceModel for #name {
            type Error = #error_name;
            fn classify_buffered_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass {
                match source {
                    #error_name::Projection(_) => ::precision_wire_model::SourceFailureClass::Operational,
                    #error_name::Field(source) => source.classify(<#model as ::precision_wire_model::BufferedSourceModel>::classify_buffered_failure),
                }
            }
            fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                match source {
                    #error_name::Projection(_) => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
                    #error_name::Field(source) => source.visit_diagnostics(<#model as ::precision_wire_model::BufferedSourceModel>::visit_buffered_failure_diagnostics, visitor),
                }
            }
            fn with_buffered_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::BufferedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::BufferedSourceConstruction>::construct_buffered(operation, source)? else { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); };
                ::std::result::Result::Ok(visitor(&value).into())
            }
        }
    })
}
