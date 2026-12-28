use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::{Style, Variant};

use super::attribute_capability::attribute_capability;
use super::field_projection::{field_value_projection, represented_field_value_projection};

pub(super) fn represented_tag(tag: &str, wire_name: impl quote::ToTokens) -> TokenStream {
    quote! {
        {
            let project = |root: &mut ::precision_wire_model::NodeVisitor<'_>| {
                root(::precision_wire_model::WireNode::Text(::precision_wire_model::WireText::Utf8(#wire_name)))
            };
            let represented = ::precision_wire_model::RepresentedValue::new(&project);
            visitor(::precision_wire_model::WireText::Utf8(#tag), &represented)?;
        }
    }
}

pub(super) fn variant_projection(
    variant: &Variant<'_>,
    tag: &TokenStream,
    content: Option<&str>,
    represented: bool,
) -> syn::Result<TokenStream> {
    let name = &variant.ident;
    match variant.style {
        Style::Unit => Ok(quote! { Self::#name => { #tag } }),
        Style::Newtype => {
            let [field] = variant.fields.as_slice() else {
                return Err(syn::Error::new_spanned(
                    variant.original,
                    "newtype variant requires exactly one field",
                ));
            };
            attribute_capability(&field.original.attrs, &[])?;
            let payload = if let (Some(content), true) = (content, represented) {
                quote! {
                    let project = |root: &mut ::precision_wire_model::NodeVisitor<'_>| {
                        ::precision_wire_model::visit_child(value, root)
                    };
                    let represented = ::precision_wire_model::RepresentedValue::new(&project);
                    visitor(::precision_wire_model::WireText::Utf8(#content), &represented)?;
                }
            } else if let Some(content) = content {
                quote! {
                    ::precision_wire_model::visit_child(
                        value,
                        &mut |node| visitor(::precision_wire_model::WireText::Utf8(#content), node),
                    )?;
                }
            } else if represented {
                quote! {
                    ::precision_wire_model::WireObject::visit_represented_members(value, visitor)?;
                }
            } else {
                quote! {
                    ::precision_wire_model::WireObject::visit_members(value, visitor)?;
                }
            };
            Ok(quote! { Self::#name(value) => { #tag #payload } })
        }
        Style::Struct if content.is_none() => {
            let names = variant.fields.iter().map(|field| {
                let member = &field.member;
                if field.attrs.skip_serializing() {
                    quote! { #member: _ }
                } else {
                    quote! { #member }
                }
            });
            let members = variant
                .fields
                .iter()
                .map(|field| {
                    let name = &field.member;
                    if represented {
                        represented_field_value_projection(field, &quote! { #name })
                    } else {
                        field_value_projection(field, &quote! { #name })
                    }
                })
                .collect::<syn::Result<Vec<_>>>()?;
            Ok(quote! { Self::#name { #(#names),* } => { #tag #(#members)* } })
        }
        _ => Err(syn::Error::new_spanned(
            variant.original,
            "tagged wire variant shape requires explicit coverage",
        )),
    }
}
