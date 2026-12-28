use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::Field;
use syn::{Generics, Ident};

use super::attribute_capability::attribute_capability;
use super::decimal_newtype_projection::decimal_newtype_projection;
use super::field_rules::field_rules;
use super::type_mentions::mentions;

pub(super) fn newtype_projection(
    name: &Ident,
    generics: &Generics,
    fields: &[Field<'_>],
) -> syn::Result<TokenStream> {
    let [field] = fields else {
        return Err(syn::Error::new_spanned(
            name,
            "single-field wire projection required",
        ));
    };
    if field.attrs.serialize_with().is_some() {
        attribute_capability(&field.original.attrs, &["with"])?;
        field_rules(field)?;
        return Ok(decimal_newtype_projection(name, generics, &field.member));
    }
    attribute_capability(&field.original.attrs, &[])?;
    let member = &field.member;
    let (implementation, arguments, conditions) = generics.split_for_impl();
    // A newtype serializes as its field, so a generic newtype is an object when its parameter is one.
    // A concrete field gets no forwarder: a predicate on a concrete type would fail for every value newtype.
    let inner = &field.original.ty;
    let object = if generics
        .type_params()
        .any(|parameter| mentions(quote! { #inner }, &parameter.ident))
    {
        let mut object_generics = generics.clone();
        object_generics
            .make_where_clause()
            .predicates
            .push(syn::parse_quote!(#inner: ::precision_wire_model::WireObject));
        let (object_implementation, object_arguments, object_conditions) =
            object_generics.split_for_impl();
        quote! {
            impl #object_implementation ::precision_wire_model::WireObject for #name #object_arguments #object_conditions {
                fn visit_members(&self, visitor: &mut ::precision_wire_model::MemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                    ::precision_wire_model::WireObject::visit_members(&self.#member, visitor)
                }
                fn visit_represented_members(&self, visitor: &mut ::precision_wire_model::RepresentedMemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                    ::precision_wire_model::WireObject::visit_represented_members(&self.#member, visitor)
                }
            }
        }
    } else {
        TokenStream::new()
    };
    Ok(quote! {
        impl #implementation ::precision_wire_model::WireValue for #name #arguments #conditions {
            fn visit_root(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                ::precision_wire_model::WireValue::visit_root(&self.#member, visitor)
            }
        }
        #object
    })
}
