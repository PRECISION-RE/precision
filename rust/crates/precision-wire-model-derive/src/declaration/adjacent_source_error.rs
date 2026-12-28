use proc_macro2::TokenStream;
use quote::quote;
use syn::{Generics, Ident};

pub(super) fn adjacent_source_error(
    error: &Ident,
    tag_error: &Ident,
    visibility: &syn::Visibility,
    generics: &Generics,
    payloads: &[TokenStream],
) -> TokenStream {
    let (implementation, _, conditions) = generics.split_for_impl();
    quote! {
        #[doc = "Original adjacent declaration conversion and traversal causes."]
        #[derive(::std::fmt::Debug, ::thiserror::Error)]
        #visibility enum #error #implementation #conditions {
            #[doc = "Required tag is absent."] #[error("adjacent tag is missing")] MissingTag,
            #[doc = "Selected payload is absent."] #[error("adjacent content is missing")] MissingContent,
            #[doc = "A second tag key was supplied."] #[error("adjacent tag is duplicated")] DuplicateTag,
            #[doc = "A second content key was supplied."] #[error("adjacent content is duplicated")] DuplicateContent,
            #[doc = "An undeclared outer member was supplied."] #[error("unknown adjacent member has {decoded_bytes} decoded bytes")] UnknownMember { #[doc = "Complete decoded name length without copying."] decoded_bytes: usize },
            #[doc = "Positional envelope arity mismatch."] #[error("adjacent sequence requires {expected} fields, found {actual}")] SequenceLength { #[doc = "Declared envelope arity."] expected: usize, #[doc = "Observed element count."] actual: usize },
            #[doc = "Internal tag model delivered an undeclared normalized ordinal."] #[error("adjacent tag model delivered an invalid ordinal")] TagDelivery,
            #[doc = "Original outer shape cause."] #[error("invalid adjacent source shape")] Shape(#[source] ::precision_wire_model::SourceShapeError),
            #[doc = "Original scoped protocol cause."] #[error("adjacent source protocol failed")] Projection(#[source] ::precision_wire_model::ProjectionError),
            #[doc = "A claimed typed stop had no returned cause."] #[error("adjacent source stopped without its claimed failure")] UnreportedTypedFailure,
            #[doc = "Complete pending content acquisition failed."] #[error("adjacent content acquisition failed")] Acquisition(#[source] ::precision_wire_model::BufferedSourceError),
            #[doc = "Original direct enum-tag operation cause."] #[error("direct adjacent tag failed")] DirectTag(#[source] ::precision_wire_model::ModelProjectionError<::precision_wire_model::ObjectModelError<#tag_error>>),
            #[doc = "Original acquired enum-tag operation cause."] #[error("acquired adjacent tag failed")] BufferedTag(#[source] ::precision_wire_model::ModelProjectionError<::precision_wire_model::BufferedModelError<::precision_wire_model::ObjectModelError<#tag_error>>>),
            #(#payloads)*
        }
    }
}
