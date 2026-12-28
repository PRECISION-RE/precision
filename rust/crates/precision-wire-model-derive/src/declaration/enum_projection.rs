use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::{Container, Style, Variant};
use serde_derive_internals::attr::TagType;
use syn::Generics;

use super::attribute_capability::attribute_capability;
use super::external_enum_projection::external_enum_projection;
use super::object_projection::object_projection;
use super::variant_projection::variant_projection;

pub(super) fn enum_projection(
    container: &Container<'_>,
    variants: &[Variant<'_>],
    generics: &Generics,
) -> syn::Result<TokenStream> {
    for variant in variants {
        attribute_capability(&variant.original.attrs, &["rename", "skip_deserializing"])?;
    }
    let name = &container.ident;
    let (implementation, arguments, conditions) = generics.split_for_impl();
    match container.attrs.tag() {
        TagType::External
            if variants
                .iter()
                .all(|variant| matches!(variant.style, Style::Unit)) =>
        {
            let arms = variants.iter().map(|variant| {
                let variant_name = &variant.ident;
                let wire_name = variant.attrs.name().serialize_name();
                quote! { Self::#variant_name => ::precision_wire_model::WireText::Utf8(#wire_name) }
            });
            Ok(quote! {
                impl #implementation ::precision_wire_model::WireValue for #name #arguments #conditions {
                    fn visit_root(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                        visitor(::precision_wire_model::WireNode::Text(match self { #(#arms),* }))
                    }
                }
            })
        }
        TagType::External => external_enum_projection(name, generics, variants),
        TagType::Adjacent { tag, content } => {
            super::adjacent_enum_projection::adjacent_enum_projection(
                container, variants, generics, tag, content,
            )
        }
        TagType::Internal { tag } => {
            let content = match container.attrs.tag() {
                TagType::Adjacent { content, .. } => Some(content.as_str()),
                _ => None,
            };
            let arms = variants.iter().map(|variant| {
                let wire_name = variant.attrs.name().serialize_name();
                let emit_tag = quote! {
                    visitor(
                        ::precision_wire_model::WireText::Utf8(#tag),
                        ::precision_wire_model::WireNode::Text(::precision_wire_model::WireText::Utf8(#wire_name)),
                    )?;
                };
                variant_projection(variant, &emit_tag, content, false)
            }).collect::<syn::Result<Vec<_>>>()?;
            let represented_arms = variants
                .iter()
                .map(|variant| {
                    let wire_name = variant.attrs.name().serialize_name();
                    let represented_tag =
                        super::variant_projection::represented_tag(tag, wire_name);
                    variant_projection(variant, &represented_tag, content, true)
                })
                .collect::<syn::Result<Vec<_>>>()?;
            Ok(object_projection(
                name,
                generics,
                &quote! { match self { #(#arms),* } },
                &quote! { match self { #(#represented_arms),* } },
            ))
        }
        TagType::None
            if variants
                .iter()
                .all(|variant| matches!(variant.style, Style::Newtype | Style::Struct)) =>
        {
            let arms = variants
                .iter()
                .map(|variant| variant_projection(variant, &TokenStream::new(), None, false))
                .collect::<syn::Result<Vec<_>>>()?;
            let represented_arms = variants
                .iter()
                .map(|variant| variant_projection(variant, &TokenStream::new(), None, true))
                .collect::<syn::Result<Vec<_>>>()?;
            Ok(object_projection(
                name,
                generics,
                &quote! { match self { #(#arms),* } },
                &quote! { match self { #(#represented_arms),* } },
            ))
        }
        TagType::None => Err(syn::Error::new_spanned(
            container.original,
            "enum representation requires explicit wire coverage",
        )),
    }
}
