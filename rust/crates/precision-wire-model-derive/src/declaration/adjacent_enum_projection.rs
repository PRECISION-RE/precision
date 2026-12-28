use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::{Container, Style, Variant};
use syn::Generics;

pub(super) fn adjacent_enum_projection(
    container: &Container<'_>,
    variants: &[Variant<'_>],
    generics: &Generics,
    tag: &str,
    content: &str,
) -> syn::Result<TokenStream> {
    let name = &container.ident;
    let mut declarations = Vec::new();
    let mut arms = Vec::new();
    let mut represented_arms = Vec::new();
    for variant in variants {
        let wire_name = variant.attrs.name().serialize_name();
        let emit_tag = quote! { visitor(::precision_wire_model::WireText::Utf8(#tag), ::precision_wire_model::WireNode::Text(::precision_wire_model::WireText::Utf8(#wire_name)))?; };
        let represented_tag = super::variant_projection::represented_tag(tag, wire_name);
        if matches!(variant.style, Style::Struct) {
            let payload = super::variant_payload::payload_declaration(
                name,
                generics,
                &variant.ident,
                &variant.fields,
            )?;
            arms.push(payload.adjacent_arm(&emit_tag, content, false));
            represented_arms.push(payload.adjacent_arm(&represented_tag, content, true));
            declarations.push(payload.declaration);
        } else {
            arms.push(super::variant_projection::variant_projection(
                variant,
                &emit_tag,
                Some(content),
                false,
            )?);
            represented_arms.push(super::variant_projection::variant_projection(
                variant,
                &represented_tag,
                Some(content),
                true,
            )?);
        }
    }
    let projection = super::object_projection::object_projection(
        name,
        generics,
        &quote! { match self { #(#arms),* } },
        &quote! { match self { #(#represented_arms),* } },
    );
    Ok(quote! { const _: () = { #(#declarations)* #projection }; })
}
