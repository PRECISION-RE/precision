use syn::punctuated::Punctuated;
use syn::{Attribute, Meta, Token};

pub(super) fn attribute_capability(
    attributes: &[Attribute],
    supported: &[&str],
) -> syn::Result<()> {
    for attribute in attributes
        .iter()
        .filter(|attribute| attribute.path().is_ident("serde"))
    {
        for meta in attribute.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)? {
            if !supported.iter().any(|name| meta.path().is_ident(name)) {
                return Err(syn::Error::new_spanned(
                    meta,
                    "unsupported Serde attribute requires explicit wire coverage",
                ));
            }
        }
    }
    Ok(())
}
