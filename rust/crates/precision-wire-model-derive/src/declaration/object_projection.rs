use proc_macro2::TokenStream;
use quote::quote;
use syn::{Generics, Ident};

pub(super) fn object_projection(
    name: &Ident,
    generics: &Generics,
    members: &TokenStream,
    represented_members: &TokenStream,
) -> TokenStream {
    let (implementation, arguments, conditions) = generics.split_for_impl();
    quote! {
        impl #implementation ::precision_wire_model::WireValue for #name #arguments #conditions {
            fn visit_root(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                visitor(::precision_wire_model::WireNode::Object(self))
            }
        }
        impl #implementation ::precision_wire_model::WireObject for #name #arguments #conditions {
            fn visit_members(&self, visitor: &mut ::precision_wire_model::MemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                #members
                ::std::ops::ControlFlow::Continue(())
            }
            fn visit_represented_members(&self, visitor: &mut ::precision_wire_model::RepresentedMemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                #represented_members
                ::std::ops::ControlFlow::Continue(())
            }
        }
    }
}
