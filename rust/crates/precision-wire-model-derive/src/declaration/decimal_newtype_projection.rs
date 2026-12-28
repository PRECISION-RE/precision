use proc_macro2::TokenStream;
use quote::quote;
use syn::{Generics, Ident, Member};

pub(super) fn decimal_newtype_projection(
    name: &Ident,
    generics: &Generics,
    member: &Member,
) -> TokenStream {
    let (implementation, arguments, conditions) = generics.split_for_impl();
    quote! {
        impl #implementation ::precision_wire_model::WireValue for #name #arguments #conditions {
            fn visit_root(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                visitor(::precision_wire_model::WireNode::Text(::precision_wire_model::WireText::Characters(self)))
            }
        }
        impl #implementation ::precision_wire_model::WireCharacters for #name #arguments #conditions {
            fn utf8_len(&self) -> usize {
                ::precision_wire_model::WireCharacters::utf8_len(
                    &::precision_decimal_integer::DecimalText::new(self.#member),
                )
            }
            fn visit_characters(&self, visitor: &mut ::precision_wire_model::CharacterVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                ::precision_wire_model::WireCharacters::visit_characters(
                    &::precision_decimal_integer::DecimalText::new(self.#member), visitor,
                )
            }
        }
    }
}
