use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

/// The projection strategy of the adjacent selection: the selected payload is projected once, after the walk.
pub(super) fn adjacent_source_conversion(
    error_path: &TokenStream,
    selection: &Ident,
    tag: &str,
    content: &str,
) -> TokenStream {
    quote! {
        fn convert(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, #error_path>, source: ::precision_wire_model::SourceNode<'_>, buffered: bool, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, #error_path> {
            let context = operation.context();
            if ::precision_wire_model::projection_checkpoint().map_err(#error_path::Projection)?.is_break() {
                return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
            }
            let bytes = ::precision_wire_model::checked_workspace_size(
                0,
                &[
                    ::std::mem::size_of::<::std::result::Result<::std::option::Option<#selection<'_>>, #error_path>>(),
                    ::std::mem::size_of::<::std::option::Option<::precision_wire_model::TypedFailureCapture>>(),
                    ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, #error_path>>(),
                    ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::Projection>, #error_path>>(),
                    ::std::mem::size_of::<::std::option::Option<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::Projection>, #error_path>>>(),
                    ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::std::ops::ControlFlow<(), ::precision_wire_model::Projection>>, #error_path>>(),
                    ::std::mem::size_of::<&::precision_wire_model::ModelOperation<'_, '_, '_, #error_path>>(),
                    ::std::mem::size_of::<::std::option::Option<(&::precision_wire_model::SourceContext<'_>, ::precision_wire_model::SourceNode<'_>, bool, &mut ::precision_wire_model::ModelVisitor<'_>)>>(),
                ],
            ).map_err(#error_path::Projection)?;
            let outcome = operation.with_local_construction(
                bytes,
                |_| Self::convert_selected(context, source, buffered, visitor).map(::std::ops::ControlFlow::Continue),
                #error_path::Projection,
                || #error_path::UnreportedTypedFailure,
            )?;
            ::std::result::Result::Ok(outcome.continue_value().unwrap_or(::precision_wire_model::Projection::Stopped))
        }

        fn convert_selected(context: &::precision_wire_model::SourceContext<'_>, source: ::precision_wire_model::SourceNode<'_>, buffered: bool, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, #error_path> {
            let buffered = buffered || source.buffered_container_consumption_in(context).is_some();
            match Self::select(context, source, buffered)? {
                ::std::option::Option::None => ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped),
                ::std::option::Option::Some(#selection { index, payload: ::std::option::Option::Some((occurrence, operation)) }) => Self::payload(context, index, occurrence, operation, #tag, #content, visitor),
                ::std::option::Option::Some(#selection { index, payload: ::std::option::Option::None }) => Self::missing(context, index, buffered, #tag, #content, visitor),
            }
        }
    }
}
