use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::Field;
use syn::{DeriveInput, Ident};

use super::source_field_type::source_field_type;

/// Extraction of one designated member from a validated source node, constructed through its own model.
///
/// Keyed sequences read the designated member of each validated element without a view: the member is
/// constructed by the same model that validates it, so no second spelling of the member exists.
#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn designated_member_source(
    input: &DeriveInput,
    fields: &[Field<'_>],
    error_name: &Ident,
    key: &Ident,
) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "designated member extraction is not covered for generic declarations",
        ));
    }
    let participating: Vec<&Field<'_>> = fields
        .iter()
        .filter(|field| !field.attrs.skip_deserializing())
        .collect();
    let (index, field) = participating
        .iter()
        .enumerate()
        .find(|(_, field)| field.original.ident.as_ref() == Some(key))
        .ok_or_else(|| {
            syn::Error::new_spanned(key, "designated member is not a participating field")
        })?;
    let ty = source_field_type(field)?;
    let decoded_name = field.attrs.name().deserialize_name();
    let variant = format_ident!("Field{}", index);
    let name = &input.ident;
    let visibility = &input.vis;
    let function = format_ident!("{}_from_source", key);
    let operation = format_ident!("__{}_source_operation", key);
    let validate = format_ident!("__{}_source_validate", key);
    let finish = format_ident!("__{}_source_finish", key);
    let failed = format_ident!("__{}_source_failed", key);
    let operation_failure = format_ident!("__{}_source_operation_failure", key);
    let operation_state = format_ident!("__{}DesignatedSourceOperationState", name);
    let validation_state = format_ident!("__{}DesignatedSourceValidationState", name);
    Ok(quote! {
        struct #operation_state<'scope, 'account, 'source> {
            context: &'scope ::precision_wire_model::SourceContext<'account>,
            source: ::precision_wire_model::SourceNode<'source>,
            grant: ::precision_wire_model::ScratchGrant<'account>,
        }
        struct #validation_state<'scope, 'account> {
            context: &'scope ::precision_wire_model::SourceContext<'account>,
            designated: &'scope mut ::std::option::Option<<#ty as ::precision_wire_model::SourceConstruction>::Value>,
            failure: &'scope mut ::std::option::Option<::precision_wire_model::ObjectModelError<#error_name>>,
        }
        impl #name {
            fn #operation_failure(
                capture: &::precision_wire_model::TypedFailureCapture,
                source: ::precision_wire_model::ObjectModelError<#error_name>,
            ) -> ::std::result::Result<::std::ops::ControlFlow<(), <#ty as ::precision_wire_model::SourceConstruction>::Value>, ::precision_wire_model::ObjectModelError<#error_name>> {
                match capture.capture() {
                    ::std::result::Result::Ok(true) => ::std::result::Result::Err(source),
                    ::std::result::Result::Ok(false) => ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                    ::std::result::Result::Err(source) => ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Projection(source)),
                }
            }

            fn #validate(
                state: &mut #validation_state<'_, '_>,
                member: ::precision_wire_model::WireText<'_>,
                occurrence: ::precision_wire_model::SourceOccurrence<'_>,
            ) -> ::std::result::Result<::std::ops::ControlFlow<()>, #error_name> {
                let matched = match member.try_equals_in(#decoded_name, state.context).map_err(#error_name::Projection)? {
                    ::std::ops::ControlFlow::Continue(matched) => matched,
                    ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                };
                if matched {
                    if state.designated.is_some() {
                        return ::std::result::Result::Err(#error_name::Duplicate { field: #decoded_name });
                    }
                    let ::std::ops::ControlFlow::Continue(value) =
                        ::precision_wire_model::construct_model_value::<#ty, _>(state.context, &occurrence)
                            .map_err(|source| #error_name::#variant { source: ::std::boxed::Box::new(source) })?
                    else {
                        return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                    };
                    if ::precision_wire_model::projection_checkpoint().map_err(#error_name::Projection)?.is_break() {
                        return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                    }
                    *state.designated = ::std::option::Option::Some(value);
                }
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()))
            }

            fn #finish(state: &mut #validation_state<'_, '_>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_name>> {
                if state.designated.is_none() {
                    return ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #error_name::Missing { field: #decoded_name } });
                }
                ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)
            }

            fn #failed(state: &mut #validation_state<'_, '_>, source: ::precision_wire_model::ObjectModelError<#error_name>) {
                *state.failure = ::std::option::Option::Some(source);
            }

            fn #operation<'scope, 'account, 'source>(
                capture: &::precision_wire_model::TypedFailureCapture,
                state: #operation_state<'scope, 'account, 'source>,
            ) -> ::std::result::Result<::std::ops::ControlFlow<(), <#ty as ::precision_wire_model::SourceConstruction>::Value>, ::precision_wire_model::ObjectModelError<#error_name>> {
                let #operation_state { context, source, grant } = state;
                let _grant = grant;
                let ::precision_wire_model::SourceNode::Object(object) = source else {
                    return Self::#operation_failure(capture, ::precision_wire_model::SourceShapeError::Mismatch {
                        expected: ::precision_wire_model::SourceShape::Object, found: source.shape(),
                    }.into());
                };
                let mut designated = ::std::option::Option::None;
                let mut validation_failure = ::std::option::Option::None;
                let ::std::ops::ControlFlow::Continue(preparation) = ::precision_wire_model::IndexedMemberPreparation::new(context, capture)? else {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                };
                let validation = #validation_state { context, designated: &mut designated, failure: &mut validation_failure };
                let outcome = preparation.visit(object, validation, Self::#validate, Self::#finish, Self::#failed);
                if let ::std::option::Option::Some(source) = validation_failure { return ::std::result::Result::Err(source); }
                let outcome = outcome.map_err(|source| ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source)))?;
                if outcome == ::precision_wire_model::Projection::Stopped { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
                match designated {
                    ::std::option::Option::Some(value) => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(value)),
                    ::std::option::Option::None => Self::#operation_failure(capture, ::precision_wire_model::ObjectModelError::Declaration { source: #error_name::Missing { field: #decoded_name } }),
                }
            }

            #[doc = concat!("Constructs the `", stringify!(#key), "` member of a validated source node.")]
            #visibility fn #function(context: &::precision_wire_model::SourceContext<'_>, source: ::precision_wire_model::SourceNode<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), <#ty as ::precision_wire_model::SourceConstruction>::Value>, ::precision_wire_model::ObjectModelError<#error_name>> {
                if ::precision_wire_model::projection_checkpoint().map_err(|source| ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source)))?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                let bytes = ::std::mem::size_of::<#operation_state<'_, '_, '_>>()
                    .saturating_add(::std::mem::size_of::<#operation_state<'_, '_, '_>>())
                    .saturating_add(::std::mem::size_of::<::std::option::Option<<#ty as ::precision_wire_model::SourceConstruction>::Value>>())
                    .saturating_add(::std::mem::size_of::<::std::option::Option<::precision_wire_model::ObjectModelError<#error_name>>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), <#ty as ::precision_wire_model::SourceConstruction>::Value>, ::precision_wire_model::ObjectModelError<#error_name>>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ProjectionError>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::IndexedMemberPreparation<'_, '_, '_, #validation_state<'_, '_>, #error_name>>, ::precision_wire_model::ObjectModelError<#error_name>>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::ScratchGrant<'_>>, ::precision_wire_model::ObjectModelError<#error_name>>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::ObjectModelError<#error_name>>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::precision_wire_model::ScratchGrant<'_>, ::precision_wire_model::ScratchRefusal>>())
                    .saturating_add(::std::mem::size_of::<::precision_wire_model::ScratchGrant<'_>>())
                    .saturating_add(::std::mem::size_of::<usize>())
                    .saturating_add(::std::mem::size_of::<usize>())
                    .saturating_add(::std::mem::size_of::<::precision_wire_model::TypedFailureCapture>())
                    .saturating_add(::std::mem::size_of::<&::precision_wire_model::TypedFailureCapture>())
                    .saturating_add(::std::mem::size_of::<&::precision_wire_model::SourceContext<'_>>())
                    .saturating_add(::std::mem::size_of::<&::precision_wire_model::SourceObject<'_>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), <#ty as ::precision_wire_model::SourceConstruction>::Value>, ::precision_wire_model::TypedFailureBoundaryError<::precision_wire_model::ObjectModelError<#error_name>>>>())
                    .saturating_add(::std::mem::size_of::<for<'scope> fn(&'scope ::precision_wire_model::TypedFailureCapture, #operation_state<'_, '_, '_>) -> ::std::result::Result<::std::ops::ControlFlow<(), <#ty as ::precision_wire_model::SourceConstruction>::Value>, ::precision_wire_model::ObjectModelError<#error_name>>>());
                let grant = context.reserve(1, u64::try_from(bytes).unwrap_or(u64::MAX));
                if ::precision_wire_model::projection_checkpoint().map_err(|source| ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source)))?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                let grant = grant?;
                let state = #operation_state { context, source, grant };
                ::precision_wire_model::with_typed_failure_state(state, Self::#operation).map_err(|error| match error {
                    ::precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
                    ::precision_wire_model::TypedFailureBoundaryError::Unreported => ::precision_wire_model::ObjectModelError::UnreportedTypedFailure,
                })
            }
        }
    })
}
