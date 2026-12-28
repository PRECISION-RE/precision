use proc_macro2::TokenStream;
use quote::quote;
use syn::{Generics, Ident, Visibility};

pub(super) fn internal_source_error(
    error: &Ident,
    tag_error: &Ident,
    visibility: &Visibility,
    generics: &Generics,
    failures: &[TokenStream],
) -> TokenStream {
    let (implementation, _, conditions) = generics.split_for_impl();
    quote! {
        #[doc = "Internal enum acquisition and declared-payload conversion failure."]
        #[derive(::std::fmt::Debug, ::thiserror::Error)]
        #visibility enum #error #implementation #conditions {
            #[doc = "A raw structural node lacks format preparation."]
            #[error("internal enum source requires format preparation")]
            Unprepared(#[source] ::precision_wire_model::SourceStagingError),
            #[doc = "Original input-ordered tag or ordinary acquisition refusal."]
            #[error("internal enum tag acquisition failed")]
            Tag(#[source] ::precision_wire_model::TaggedSourceError<#tag_error>),
            #[doc = "An internally tagged unit has a nonempty positional payload."]
            #[error("internal unit payload contains an element")]
            UnitElement,
            #[doc = "The unit payload producer violated scoped sequence traversal."]
            #[error("internal unit payload traversal failed")]
            UnitTraversal(#[source] ::precision_wire_model::ObjectModelError<::std::convert::Infallible>),
            #[doc = "Normalized named payload did not project an object."]
            #[error("normalized internal payload is not an object")]
            NormalizedNotObject,
            #[doc = "Normalized payload violated its checked producer protocol."]
            #[error("internal payload projection failed")]
            Projection(#[source] ::precision_wire_model::ProjectionError),
            #[doc = "A typed internal conversion stop had no concrete failure."]
            #[error("internal source stopped without its typed failure")]
            UnreportedTypedFailure,
            #[doc = "The selected identifier is outside the generated declaration."]
            #[error("internal selected ordinal {index} exceeds {variants} variants")]
            SelectedOrdinal { #[doc = "Selected identifier."] index: usize, #[doc = "Participating variant count."] variants: usize },
            #(#failures)*
        }
    }
}
