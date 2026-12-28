use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::Container;
use syn::punctuated::Punctuated;
use syn::{Data, DeriveInput, Fields, Ident, Meta, Token};

pub(super) fn source_declaration(
    input: &DeriveInput,
    container: &Container<'_>,
    source: Option<&Ident>,
) -> syn::Result<TokenStream> {
    let Some(source) = source else {
        return Ok(TokenStream::new());
    };
    let Data::Struct(declaration) = &input.data else {
        return Err(syn::Error::new_spanned(
            input,
            "owned source requires a struct declaration",
        ));
    };
    let Fields::Named(fields) = &declaration.fields else {
        return Err(syn::Error::new_spanned(
            input,
            "owned source requires named fields",
        ));
    };
    let generics = &input.generics;
    let (_, type_generics, where_clause) = generics.split_for_impl();
    let expected: syn::Type = syn::parse_quote!(#source #type_generics);
    let Some(actual) = container.attrs.type_try_from() else {
        return Err(syn::Error::new_spanned(
            input,
            "owned source requires an explicit Serde try_from target",
        ));
    };
    if quote!(#actual).to_string() != quote!(#expected).to_string() {
        return Err(syn::Error::new_spanned(
            actual,
            "Serde try_from must name the generated owned source with its type arguments",
        ));
    }
    let mut attributes = Vec::new();
    for attribute in input
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("serde"))
    {
        let members = attribute.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
        let retained = members
            .iter()
            .filter(|member| !member.path().is_ident("try_from"));
        attributes.push(quote!(#[serde(#(#retained),*)]));
    }
    Ok(quote! {
        #[derive(::serde::Deserialize)]
        #(#attributes)*
        struct #source #generics #where_clause #fields
    })
}
