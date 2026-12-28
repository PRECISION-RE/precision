use proc_macro2::TokenStream;
use quote::quote;
use syn::{GenericParam, Generics, Ident, Visibility};

pub(super) fn view_projection(
    name: &Ident,
    view: &Ident,
    visibility: &Visibility,
    generics: &Generics,
) -> TokenStream {
    let (implementation, arguments, conditions) = generics.split_for_impl();
    let parameters = generics
        .params
        .iter()
        .map(|parameter| match parameter {
            GenericParam::Lifetime(parameter) => {
                let lifetime = &parameter.lifetime;
                quote! { #lifetime }
            }
            GenericParam::Type(parameter) => {
                let ident = &parameter.ident;
                quote! { #ident }
            }
            GenericParam::Const(parameter) => {
                let ident = &parameter.ident;
                quote! { #ident }
            }
        })
        .collect::<Vec<_>>();
    let mut view_generics = generics.clone();
    view_generics
        .params
        .insert(0, syn::parse_quote!('__precision_wire));
    let (view_implementation, view_arguments, view_conditions) = view_generics.split_for_impl();
    // A view with a type parameter names its traits explicitly; a derive would add a bound on
    // that parameter the declaration does not need. Lifetime and const parameters take no bound.
    let (derives, copying) = if generics.type_params().next().is_none() {
        (quote! { #[derive(Debug, Clone, Copy)] }, TokenStream::new())
    } else {
        (
            TokenStream::new(),
            quote! {
                impl #view_implementation Copy for #view #view_arguments #view_conditions {}
                impl #view_implementation Clone for #view #view_arguments #view_conditions {
                    fn clone(&self) -> Self { Self(self.0) }
                }
                impl #view_implementation ::core::fmt::Debug for #view #view_arguments #view_conditions {
                    fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        formatter.debug_tuple(stringify!(#view)).field(&self.0).finish()
                    }
                }
            },
        )
    };
    quote! {
        #[doc = concat!("Immutable borrowed wire view of [`", stringify!(#name), "`].")]
        #derives
        #visibility struct #view #view_generics (&'__precision_wire #name #arguments) #view_conditions;
        #copying
        impl #view_implementation ::precision_wire_model::WireValue for #view #view_arguments #view_conditions {
            fn visit_root(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                ::precision_wire_model::WireValue::visit_root(self.0, visitor)
            }
        }
        impl #implementation #name #arguments #conditions {
            #[doc = "Borrows the immutable wire representation."]
            #[must_use]
            #visibility fn wire_view(&self) -> #view<'_, #(#parameters),*> { #view(self) }
        }
    }
}
