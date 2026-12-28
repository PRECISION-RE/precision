use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::Field;

use super::field_rules::field_rules;

pub(super) fn field_projection(field: &Field<'_>) -> syn::Result<TokenStream> {
    let member = &field.member;
    field_value_projection(field, &quote! { &self.#member })
}

pub(super) fn represented_field_projection(field: &Field<'_>) -> syn::Result<TokenStream> {
    let member = &field.member;
    represented_field_value_projection(field, &quote! { &self.#member })
}

pub(super) fn represented_field_value_projection(
    field: &Field<'_>,
    value: &TokenStream,
) -> syn::Result<TokenStream> {
    field_value_projection_mode(field, value, true)
}

pub(super) fn field_value_projection(
    field: &Field<'_>,
    value: &TokenStream,
) -> syn::Result<TokenStream> {
    field_value_projection_mode(field, value, false)
}

fn field_value_projection_mode(
    field: &Field<'_>,
    value: &TokenStream,
    represented: bool,
) -> syn::Result<TokenStream> {
    field_rules(field)?;
    if field.attrs.skip_serializing() {
        return Ok(TokenStream::new());
    }
    let wire_name = field.attrs.name().serialize_name();
    let projected = if field.attrs.serialize_with().is_some() {
        quote! { &::precision_decimal_integer::DecimalText::new(*#value) }
    } else {
        quote! { #value }
    };
    let visit = if represented {
        quote! {
            {
                let project = |root: &mut ::precision_wire_model::NodeVisitor<'_>| {
                    ::precision_wire_model::visit_child(#projected, root)
                };
                let represented = ::precision_wire_model::RepresentedValue::new(&project);
                visitor(::precision_wire_model::WireText::Utf8(#wire_name), &represented)?;
            }
        }
    } else {
        quote! {
            ::precision_wire_model::visit_child(
                #projected,
                &mut |node| visitor(::precision_wire_model::WireText::Utf8(#wire_name), node),
            )?;
        }
    };
    Ok(match field.attrs.skip_serializing_if() {
        Some(predicate) => quote! { if !#predicate(#value) { #visit } },
        None => visit,
    })
}
