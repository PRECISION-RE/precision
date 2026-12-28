use super::field_projection::{field_value_projection, represented_field_value_projection};
use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use serde_derive_internals::ast::Field;
use syn::{GenericParam, Generics, Ident, parse_quote};

/// Generated payload object of one struct variant and the match arm that delivers it.
pub(super) struct PayloadDeclaration {
    pub(super) declaration: TokenStream,
    binding: TokenStream,
    payload: TokenStream,
    pattern: TokenStream,
}

impl PayloadDeclaration {
    pub(super) fn adjacent_arm(
        &self,
        tag: &TokenStream,
        content: &str,
        represented: bool,
    ) -> TokenStream {
        let Self {
            binding,
            payload,
            pattern,
            ..
        } = self;
        if represented {
            quote! { #pattern => { #tag let payload = #payload #binding; let project = |root: &mut ::precision_wire_model::NodeVisitor<'_>| ::precision_wire_model::visit_child(&payload, root); let represented = ::precision_wire_model::RepresentedValue::new(&project); visitor(::precision_wire_model::WireText::Utf8(#content), &represented)?; } }
        } else {
            quote! { #pattern => { #tag let payload = #payload #binding; visitor(::precision_wire_model::WireText::Utf8(#content), ::precision_wire_model::WireNode::Object(&payload))?; } }
        }
    }

    pub(super) fn arm(&self, wire_name: impl ToTokens) -> TokenStream {
        let Self {
            binding,
            payload,
            pattern,
            ..
        } = self;
        quote! {
            #pattern => {
                let payload = #payload #binding;
                visitor(::precision_wire_model::WireNode::Object(
                    &ExternalVariantEnvelope { name: #wire_name, payload: &payload },
                ))
            }
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn payload_declaration(
    name: &Ident,
    generics: &Generics,
    variant_name: &Ident,
    fields: &[Field<'_>],
) -> syn::Result<PayloadDeclaration> {
    let payload = format_ident!("{}{}Payload", name, variant_name);
    let participating = fields
        .iter()
        .filter(|field| !field.attrs.skip_serializing())
        .collect::<Vec<_>>();
    let mut payload_generics = generics.clone();
    payload_generics
        .params
        .insert(0, parse_quote!('__precision_wire));
    let (payload_implementation, payload_arguments, payload_conditions) =
        payload_generics.split_for_impl();
    let type_parameters = generics
        .type_params()
        .map(|parameter| &parameter.ident)
        .collect::<Vec<_>>();
    let lifetime_parameters = generics
        .lifetimes()
        .map(|parameter| &parameter.lifetime)
        .collect::<Vec<_>>();
    let generic_arguments = generics.params.iter().map(|parameter| match parameter {
        GenericParam::Lifetime(parameter) => {
            let lifetime = &parameter.lifetime;
            quote! { #lifetime }
        }
        GenericParam::Type(parameter) => {
            let name = &parameter.ident;
            quote! { #name }
        }
        GenericParam::Const(parameter) => {
            let name = &parameter.ident;
            quote! { #name }
        }
    });
    let payload_path = if generics.params.is_empty() {
        quote! { #payload }
    } else {
        quote! { #payload::<'_, #(#generic_arguments),*> }
    };
    let marker_needed = !generics.params.is_empty() || participating.is_empty();
    let marker = marker_needed.then(|| quote! { marker: ::core::marker::PhantomData<(&'__precision_wire (), #(&#lifetime_parameters (),)* #(*const #type_parameters,)*)> });
    let marker_value = marker_needed.then(|| quote! { marker: ::core::marker::PhantomData });
    let declared = participating.iter().map(|field| {
        let member = &field.member;
        let ty = &field.original.ty;
        quote! { #member: &'__precision_wire #ty }
    });
    let members = participating
        .iter()
        .map(|field| {
            let member = &field.member;
            field_value_projection(field, &quote! { self.#member })
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let represented_members = participating
        .iter()
        .map(|field| {
            let member = &field.member;
            represented_field_value_projection(field, &quote! { self.#member })
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let names = fields.iter().map(|field| {
        let member = &field.member;
        if field.attrs.skip_serializing() {
            quote! { #member: _ }
        } else {
            quote! { #member }
        }
    });
    let initializers = participating.iter().map(|field| {
        let member = &field.member;
        quote! { #member }
    });
    let declaration = quote! {
        struct #payload #payload_implementation #payload_conditions {
            #(#declared,)*
            #marker
        }

        impl #payload_implementation ::core::fmt::Debug for #payload #payload_arguments #payload_conditions {
            fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                formatter.debug_struct(stringify!(#payload)).finish_non_exhaustive()
            }
        }

        impl #payload_implementation ::precision_wire_model::WireValue for #payload #payload_arguments #payload_conditions {
            fn visit_root(
                &self,
                visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
            ) -> ::std::ops::ControlFlow<()> {
                visitor(::precision_wire_model::WireNode::Object(self))
            }
        }

        impl #payload_implementation ::precision_wire_model::WireObject for #payload #payload_arguments #payload_conditions {
            fn visit_members(
                &self,
                visitor: &mut ::precision_wire_model::MemberVisitor<'_>,
            ) -> ::std::ops::ControlFlow<()> {
                #(#members)*
                ::std::ops::ControlFlow::Continue(())
            }
            fn visit_represented_members(
                &self,
                visitor: &mut ::precision_wire_model::RepresentedMemberVisitor<'_>,
            ) -> ::std::ops::ControlFlow<()> {
                #(#represented_members)*
                ::std::ops::ControlFlow::Continue(())
            }
        }
    };
    Ok(PayloadDeclaration {
        declaration,
        binding: quote! { { #(#initializers,)* #marker_value } },
        payload: payload_path,
        pattern: quote! { Self::#variant_name { #(#names),* } },
    })
}
