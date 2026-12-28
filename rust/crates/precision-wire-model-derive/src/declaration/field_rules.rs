use serde_derive_internals::ast::Field;
use serde_derive_internals::attr::Default;

use super::attribute_capability::attribute_capability;

pub(super) fn field_rules(field: &Field<'_>) -> syn::Result<()> {
    attribute_capability(
        &field.original.attrs,
        &["rename", "default", "skip", "skip_serializing_if", "with"],
    )?;
    if let Some(serializer) = field.attrs.serialize_with() {
        let supported = super::decimal_adapter_path::decimal_adapter_path(serializer, "serialize");
        if !supported {
            return Err(syn::Error::new_spanned(
                serializer,
                "custom serializer requires an explicit wire hook",
            ));
        }
    }
    if let Default::Path(path) = field.attrs.default() {
        return Err(syn::Error::new_spanned(
            path,
            "custom field default requires an explicit wire hook",
        ));
    }
    if let Some(predicate) = field.attrs.skip_serializing_if() {
        let path = &predicate.path;
        let mut segments = path.segments.iter();
        let supported = match (segments.next(), segments.next(), segments.next()) {
            (Some(owner), Some(method), None) => {
                predicate.qself.is_none()
                    && path.leading_colon.is_none()
                    && matches!(owner.arguments, syn::PathArguments::None)
                    && matches!(method.arguments, syn::PathArguments::None)
                    && ((owner.ident == "Option" && method.ident == "is_none")
                        || (owner.ident == "Vec" && method.ident == "is_empty"))
            }
            _ => false,
        };
        if !supported {
            return Err(syn::Error::new_spanned(
                predicate,
                "unsupported field skip predicate requires an explicit wire hook",
            ));
        }
    }
    Ok(())
}
