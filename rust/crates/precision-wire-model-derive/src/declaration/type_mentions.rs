use proc_macro2::{TokenStream, TokenTree};
use syn::Ident;

/// Whether generated or declared tokens name the identifier, including inside groups.
pub(super) fn mentions(tokens: TokenStream, identifier: &Ident) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => ident == *identifier,
        TokenTree::Group(group) => mentions(group.stream(), identifier),
        TokenTree::Punct(_) | TokenTree::Literal(_) => false,
    })
}
