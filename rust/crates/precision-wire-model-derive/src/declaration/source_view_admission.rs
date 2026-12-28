use proc_macro2::TokenStream;
use quote::quote;

pub(super) fn source_validation_checkpoint() -> TokenStream {
    quote! {
        if ::precision_wire_model::projection_checkpoint().map_err(|source| ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source)))?.is_break() {
            return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
        }
    }
}

pub(super) fn validation_result_admission(error_path: &TokenStream) -> TokenStream {
    let checkpoint = source_validation_checkpoint();
    quote! {
        #checkpoint
        let validation_result_memory = context.reserve(1, (
            ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_path>>>()
            + ::std::mem::size_of::<&::precision_wire_model::SourceContext<'_>>()
            + ::std::mem::size_of::<::std::result::Result<::precision_wire_model::ScratchGrant<'_>, ::precision_wire_model::ScratchRefusal>>()
            + ::std::mem::size_of::<::precision_wire_model::ScratchGrant<'_>>()
        ) as u64);
        #checkpoint
        let validation_result_memory = validation_result_memory?;
    }
}

/// Admits a generated scoped source view and its enclosing failure owner.
pub(super) fn source_view_admission(
    view: &TokenStream,
    error_path: &TokenStream,
    additional: &TokenStream,
) -> TokenStream {
    quote! {
        if ::precision_wire_model::projection_checkpoint().map_err(|source| ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source)))?.is_break() {
            return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
        }
        let view_grant = context.reserve(1, (::std::mem::size_of::<#view>()
            + ::std::mem::size_of::<::precision_wire_model::TypedFailureCapture>()
            + #additional
            + ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::TypedFailureBoundaryError<::precision_wire_model::ObjectModelError<#error_path>>>>()
            + ::std::mem::size_of::<::std::result::Result<::precision_wire_model::ScratchGrant<'_>, ::precision_wire_model::ScratchRefusal>>()
            + ::std::mem::size_of::<::precision_wire_model::ScratchGrant<'_>>()) as u64);
        if ::precision_wire_model::projection_checkpoint().map_err(|source| ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source)))?.is_break() {
            return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
        }
        let view_grant = view_grant?;
    }
}
