use super::attribute_capability::attribute_capability;
use super::decimal_adapter_path::decimal_adapter_path;
use super::field_rules::field_rules;
use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::Field;

pub(super) fn source_field_type(field: &Field<'_>) -> syn::Result<TokenStream> {
    source_field_rules(field)?;
    let mut model: Option<syn::Type> = None;
    for attribute in field
        .original
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("wire_source"))
    {
        attribute.parse_nested_meta(|meta| {
            if !meta.path.is_ident("model") {
                return Err(meta.error("unsupported field source option"));
            }
            if model.is_some() {
                return Err(meta.error("duplicate field source model"));
            }
            model = Some(meta.value()?.parse()?);
            Ok(())
        })?;
    }
    if let Some(model) = model {
        if field.attrs.deserialize_with().is_some() {
            return Err(syn::Error::new_spanned(
                field.original,
                "field source model conflicts with deserialize conversion",
            ));
        }
        return Ok(quote!(#model));
    }
    let ty = field.ty;
    if let Some(adapter) = field.attrs.deserialize_with() {
        if !decimal_adapter_path(adapter, "deserialize") {
            return Err(syn::Error::new_spanned(
                adapter,
                "custom source conversion requires an explicit model hook",
            ));
        }
        Ok(quote!(::precision_decimal_integer::DecimalText<#ty>))
    } else {
        Ok(quote!(#ty))
    }
}

pub(super) fn source_field_rules(field: &Field<'_>) -> syn::Result<()> {
    attribute_capability(
        &field.original.attrs,
        &["rename", "with", "default", "skip_serializing_if", "skip"],
    )?;
    field_rules(field)
}
