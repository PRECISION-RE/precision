use proc_macro2::TokenStream;
use quote::quote;
use syn::{GenericParam, Generics, Ident, WherePredicate, parse_quote};

use super::type_mentions::mentions;

/// The declaration's type and const arguments for its source error: never a lifetime.
fn error_arguments(generics: &Generics) -> Vec<TokenStream> {
    generics
        .params
        .iter()
        .filter_map(|parameter| match parameter {
            GenericParam::Lifetime(_) => None,
            GenericParam::Type(parameter) => {
                let ident = &parameter.ident;
                Some(quote! { #ident })
            }
            GenericParam::Const(parameter) => {
                let ident = &parameter.ident;
                Some(quote! { #ident })
            }
        })
        .collect()
}

/// The source error path: the declaration's type and const arguments, never a lifetime.
pub(super) fn error_path(error_name: &Ident, generics: &Generics) -> TokenStream {
    let arguments = error_arguments(generics);
    if arguments.is_empty() {
        quote! { #error_name }
    } else {
        quote! { #error_name::<#(#arguments),*> }
    }
}

/// The source error as a type: the declaration's type and const arguments in angle brackets.
pub(super) fn error_type(error_name: &Ident, generics: &Generics) -> TokenStream {
    let arguments = error_arguments(generics);
    if arguments.is_empty() {
        quote! { #error_name }
    } else {
        quote! { #error_name<#(#arguments),*> }
    }
}

/// The source error's generics: its type and const parameters with their bounds.
pub(super) fn error_generics(generics: &Generics) -> Generics {
    let mut error = generics.clone();
    error.params = error
        .params
        .into_iter()
        .filter(|parameter| !matches!(parameter, GenericParam::Lifetime(_)))
        .collect();
    error
}

/// The declaration's generics with the field model requirements and the source error bounds.
pub(super) fn source_bounds(generics: &Generics, predicates: Vec<WherePredicate>) -> Generics {
    let mut source_generics = generics.clone();
    let clause = source_generics.make_where_clause();
    for predicate in predicates {
        clause.predicates.push(predicate);
    }
    // The source error is Debug, Error and 'static, which each parameter must satisfy.
    for parameter in generics.type_params() {
        let ident = &parameter.ident;
        clause
            .predicates
            .push(parse_quote!(#ident: ::std::fmt::Debug + 'static));
    }
    source_generics
}

/// The lifetime, type and const parameters as argument tokens, in declaration order.
pub(super) fn arguments(generics: &Generics) -> Vec<TokenStream> {
    generics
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
        .collect()
}

/// Declared parameters that no field conversion names, as phantom types: a const parameter by an array of units, a type by itself.
pub(super) fn unused_parameters(generics: &Generics, variants: &[TokenStream]) -> Vec<TokenStream> {
    let variant_tokens = quote! { #(#variants)* };
    generics
        .params
        .iter()
        .filter_map(|parameter| match parameter {
            GenericParam::Lifetime(_) => None,
            GenericParam::Type(parameter) => {
                let ident = &parameter.ident;
                (!mentions(variant_tokens.clone(), ident)).then(|| quote! { #ident })
            }
            GenericParam::Const(parameter) => {
                let ident = &parameter.ident;
                (!mentions(variant_tokens.clone(), ident)).then(|| quote! { [(); #ident] })
            }
        })
        .collect()
}

/// Declared lifetimes that no field conversion names; only a view carries them, by a shared reference to unit.
pub(super) fn unused_lifetimes(generics: &Generics, variants: &[TokenStream]) -> Vec<TokenStream> {
    let variant_tokens = quote! { #(#variants)* };
    generics
        .lifetimes()
        .filter_map(|parameter| {
            let lifetime = &parameter.lifetime;
            (!mentions(variant_tokens.clone(), &lifetime.ident)).then(|| quote! { &#lifetime () })
        })
        .collect()
}

/// Every declared parameter as a marker type, so a declaration item uses each of them.
pub(super) fn markers(generics: &Generics) -> Vec<TokenStream> {
    generics
        .params
        .iter()
        .map(|parameter| match parameter {
            GenericParam::Lifetime(parameter) => {
                let lifetime = &parameter.lifetime;
                quote! { &#lifetime () }
            }
            GenericParam::Type(parameter) => {
                let ident = &parameter.ident;
                quote! { #ident }
            }
            GenericParam::Const(parameter) => {
                let ident = &parameter.ident;
                quote! { [(); #ident] }
            }
        })
        .collect()
}

/// The error variant that carries unused declared parameters; no conversion produces it.
pub(super) fn phantom_variant(unused: &[TokenStream]) -> TokenStream {
    quote! {
        #[doc = "Declared source parameter without a wire-visible use; never produced."]
        #[error("unreachable source parameter")]
        Parameter(::std::convert::Infallible, ::std::marker::PhantomData<(#(#unused,)*)>),
    }
}

/// The payload's declared item: a unit struct, or a struct that uses every declared parameter.
pub(super) fn payload_item(
    visibility: &syn::Visibility,
    model: &Ident,
    generics: &Generics,
) -> TokenStream {
    if generics.params.is_empty() {
        return quote! { #visibility struct #model; };
    }
    let (implementation, _, conditions) = generics.split_for_impl();
    let markers = markers(generics);
    quote! {
        #visibility struct #model #implementation #conditions {
            marker: ::std::marker::PhantomData<(#(#markers,)*)>,
        }
    }
}
