use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::{Style, Variant};
use syn::{Generics, Ident};

use super::attribute_capability::attribute_capability;
use super::variant_payload::payload_declaration;

/// Projects an externally tagged enum whose variants mix unit, newtype and struct shapes.
///
/// The enum carries value capability only. Each non-unit branch is delivered as a single-member object
/// whose member name is the variant's Serde spelling; the member value is the newtype payload itself or
/// a struct-variant payload object that borrows the declared fields.
pub(super) fn external_enum_projection(
    name: &Ident,
    generics: &Generics,
    variants: &[Variant<'_>],
) -> syn::Result<TokenStream> {
    let (implementation, arguments, conditions) = generics.split_for_impl();
    let mut declarations = Vec::new();
    let mut arms = Vec::new();
    for variant in variants {
        let variant_name = &variant.ident;
        let wire_name = variant.attrs.name().serialize_name();
        match variant.style {
            Style::Unit => arms.push(quote! {
                Self::#variant_name => visitor(::precision_wire_model::WireNode::Text(
                    ::precision_wire_model::WireText::Utf8(#wire_name),
                ))
            }),
            Style::Newtype => {
                let [field] = variant.fields.as_slice() else {
                    return Err(syn::Error::new_spanned(
                        variant.original,
                        "newtype variant requires exactly one field",
                    ));
                };
                attribute_capability(&field.original.attrs, &[])?;
                arms.push(quote! {
                    Self::#variant_name(value) => visitor(::precision_wire_model::WireNode::Object(
                        &ExternalVariantEnvelope { name: #wire_name, payload: value },
                    ))
                });
            }
            Style::Struct => {
                let payload = payload_declaration(name, generics, variant_name, &variant.fields)?;
                arms.push(payload.arm(wire_name));
                declarations.push(payload.declaration);
            }
            Style::Tuple => {
                return Err(syn::Error::new_spanned(
                    variant.original,
                    "tagged wire variant shape requires explicit coverage",
                ));
            }
        }
    }
    Ok(quote! {
        const _: () = {
            #[derive(Debug)]
            struct ExternalVariantEnvelope<'__precision_wire, Payload: ?Sized> {
                name: &'static str,
                payload: &'__precision_wire Payload,
            }

            impl<'__precision_wire, Payload: ::precision_wire_model::WireValue + ?Sized>
                ::precision_wire_model::WireObject
                for ExternalVariantEnvelope<'__precision_wire, Payload>
            {
                fn visit_members(
                    &self,
                    visitor: &mut ::precision_wire_model::MemberVisitor<'_>,
                ) -> ::std::ops::ControlFlow<()> {
                    ::precision_wire_model::visit_child(
                        self.payload,
                        &mut |node| visitor(::precision_wire_model::WireText::Utf8(self.name), node),
                    )
                }
                fn visit_represented_members(
                    &self,
                    visitor: &mut ::precision_wire_model::RepresentedMemberVisitor<'_>,
                ) -> ::std::ops::ControlFlow<()> {
                    let project = |root: &mut ::precision_wire_model::NodeVisitor<'_>| {
                        ::precision_wire_model::visit_child(self.payload, root)
                    };
                    let value = ::precision_wire_model::RepresentedValue::new(&project);
                    visitor(::precision_wire_model::WireText::Utf8(self.name), &value)
                }
            }

            #(#declarations)*

            impl #implementation ::precision_wire_model::WireValue for #name #arguments #conditions {
                fn visit_root(
                    &self,
                    visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
                ) -> ::std::ops::ControlFlow<()> {
                    match self {
                        #(#arms),*
                    }
                }
            }
        };
    })
}
