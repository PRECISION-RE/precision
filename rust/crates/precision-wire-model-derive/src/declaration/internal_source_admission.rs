use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

pub(super) fn refusal(error: &TokenStream) -> TokenStream {
    quote! { |source| #error::Tag(::precision_wire_model::TaggedSourceError::Projection { source: ::precision_wire_model::ProjectionError::Scratch(source) }) }
}

pub(super) fn declaration(execution: &Ident, has_unit: bool) -> TokenStream {
    let unit_state = has_unit.then(|| quote! {
        #[builder(default)] nonempty: bool,
        unit_failure: ::std::option::Option<::precision_wire_model::ObjectModelError<::std::convert::Infallible>>,
    });
    quote! {
        #[derive(::bon::Builder)]
        #[builder(start_fn(vis = ""), builder_type(vis = ""))]
        struct #execution<Failure> {
            failure: ::std::option::Option<Failure>,
            #unit_state
        }
    }
}

pub(super) fn executor(
    error: &TokenStream,
    identifier_error: &Ident,
    execution: &Ident,
    source_input: &TokenStream,
    has_unit: bool,
) -> TokenStream {
    let unit_bytes = has_unit.then(|| quote! {
        ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::IndexedElementPreparation<'_, '_, '_, &mut #execution<#error>, ::std::convert::Infallible>>, ::precision_wire_model::ObjectModelError<::std::convert::Infallible>>>(),
        ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ProjectionError>>(),
    });
    quote! {
        if ::precision_wire_model::projection_checkpoint()
            .map_err(|source| #error::Tag(::precision_wire_model::TaggedSourceError::Projection { source }))?
            .is_break()
        {
            return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
        }

        // The acquired result and its mapped error can overlap. The local
        // protocol wraps the selected reply after that conversion has ended.
        let converted = ::precision_wire_model::checked_workspace_size(0, &[
            ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, #error>>(),
            ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::TaggedSourceError<#identifier_error>>>(),
        ]).map_err(|source| #error::Tag(::precision_wire_model::TaggedSourceError::Projection { source }))?;
        let wrapped = ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::Projection>, #error>>()
            .max(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::std::ops::ControlFlow<(), ::precision_wire_model::Projection>>, #error>>());
        let bytes = ::precision_wire_model::checked_workspace_size(converted.max(wrapped as u64), &[
            ::std::mem::size_of::<#execution<#error>>(),
            ::std::mem::size_of::<::std::option::Option<::precision_wire_model::TypedFailureCapture>>(),
            ::std::mem::size_of::<::std::cell::Cell<bool>>(),
            ::std::mem::size_of::<&::std::cell::Cell<bool>>(),
            ::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, #source_input, &mut ::precision_wire_model::ModelVisitor<'_>, &::std::cell::Cell<bool>)>(),
            ::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, #source_input, &mut ::precision_wire_model::ModelVisitor<'_>, &mut #execution<#error>)>(),
            ::std::mem::size_of::<::std::option::Option<#identifier_error>>(),
            ::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture)>(),
            ::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture, &mut ::std::option::Option<#identifier_error>)>(),
            ::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture, &mut ::std::option::Option<#identifier_error>)>(),
            ::std::mem::size_of::<fn(&mut (&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture, &mut ::std::option::Option<#identifier_error>), &dyn ::precision_wire_model::SourceValue) -> ::std::result::Result<::std::ops::ControlFlow<(), usize>, #identifier_error>>(),
            ::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, &mut #execution<#error>, &mut ::precision_wire_model::ModelVisitor<'_>)>(),
            ::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, &mut #execution<#error>, &mut ::precision_wire_model::ModelVisitor<'_>)>(),
            ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), usize>, #identifier_error>>(),
            ::std::mem::size_of::<for<'payload> fn(&::precision_wire_model::TypedFailureCapture, &mut (&::precision_wire_model::SourceContext<'_>, &mut #execution<#error>, &mut ::precision_wire_model::ModelVisitor<'_>), &usize, ::precision_wire_model::BufferedSource<'payload>) -> ::std::ops::ControlFlow<()>>(),
            ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::ProjectionError>>(),
            ::std::mem::size_of::<usize>(),
            #unit_bytes
        ]).map_err(|source| #error::Tag(::precision_wire_model::TaggedSourceError::Projection { source }))?;
    }
}
