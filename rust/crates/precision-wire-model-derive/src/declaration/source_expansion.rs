use super::attribute_capability::attribute_capability;
use super::source_model_contract::SourceModelContract;
use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::{Container, Data, Field, Style, Variant};
use serde_derive_internals::{Ctxt, Derive};
use syn::{DeriveInput, Ident};

pub(crate) fn expand_source(input: &DeriveInput) -> syn::Result<TokenStream> {
    let mut error_name: Option<Ident> = None;
    let mut buffered_error: Option<Ident> = None;
    let mut constructed = false;
    let mut borrowed = false;
    let mut key: Option<Ident> = None;
    for attribute in input
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("wire_source"))
    {
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("error") {
                if error_name.is_some() {
                    return Err(meta.error("duplicate direct source error name"));
                }
                error_name = Some(meta.value()?.parse()?);
            } else if meta.path.is_ident("constructed") {
                if constructed {
                    return Err(meta.error("duplicate constructed source option"));
                }
                constructed = true;
            } else if meta.path.is_ident("borrowed") {
                if borrowed {
                    return Err(meta.error("duplicate borrowed projection option"));
                }
                borrowed = true;
            } else if meta.path.is_ident("key") {
                if key.is_some() {
                    return Err(meta.error("duplicate designated source key option"));
                }
                key = Some(meta.value()?.parse()?);
            } else if meta.path.is_ident("buffered_error") {
                if buffered_error.is_some() {
                    return Err(meta.error("duplicate buffered source error name"));
                }
                buffered_error = Some(meta.value()?.parse()?);
            } else {
                return Err(meta.error("unsupported source declaration option"));
            }
            Ok(())
        })?;
    }
    let error_name = error_name.ok_or_else(|| {
        syn::Error::new_spanned(input, "wire_source(error = ErrorName) is required")
    })?;
    attribute_capability(
        &input.attrs,
        &[
            "rename",
            "rename_all",
            "deny_unknown_fields",
            "transparent",
            "tag",
            "content",
        ],
    )?;
    let context = Ctxt::new();
    let container = Container::from_ast(
        &context,
        input,
        Derive::Deserialize,
        &syn::parse_quote!(__precision_source_private),
    );
    context.check()?;
    let container = container
        .ok_or_else(|| syn::Error::new_spanned(input, "invalid Deserialize declaration"))?;
    validate_borrowed_projection(input, &container, constructed, borrowed)?;
    let direct = expand_contract(
        input,
        &container,
        &error_name,
        SourceModelContract::Direct,
        constructed,
        borrowed,
        key.as_ref(),
    )?;
    let buffered_constructed = constructed
        && (matches!(&container.data, Data::Struct(..))
            || matches!(
                container.attrs.tag(),
                serde_derive_internals::attr::TagType::External
                    | serde_derive_internals::attr::TagType::Internal { .. }
                    | serde_derive_internals::attr::TagType::Adjacent { .. }
            ));
    let buffered = match buffered_error {
        Some(error_name) => expand_contract(
            input,
            &container,
            &error_name,
            SourceModelContract::Buffered,
            buffered_constructed,
            borrowed,
            None,
        )?,
        None => TokenStream::new(),
    };
    Ok(quote! { #direct #buffered })
}

fn validate_borrowed_projection(
    input: &DeriveInput,
    container: &Container<'_>,
    constructed: bool,
    borrowed: bool,
) -> syn::Result<()> {
    if borrowed
        && (!constructed
            || container.attrs.transparent()
            || !(matches!(&container.data, Data::Struct(Style::Struct, _))
                || matches!(
                    (&container.data, container.attrs.tag()),
                    (
                        Data::Enum(_),
                        serde_derive_internals::attr::TagType::Internal { .. }
                    )
                )))
    {
        return Err(syn::Error::new_spanned(
            input,
            "borrowed constructed projection requires named fields or an internal enum",
        ));
    }
    Ok(())
}

fn expand_contract(
    input: &DeriveInput,
    container: &Container<'_>,
    error_name: &Ident,
    contract: SourceModelContract,
    constructed: bool,
    borrowed: bool,
    designated: Option<&Ident>,
) -> syn::Result<TokenStream> {
    if designated.is_some()
        && (constructed
            || container.attrs.transparent()
            || !matches!(&container.data, Data::Struct(Style::Struct, _)))
    {
        return Err(syn::Error::new_spanned(
            input,
            "designated source key requires a named struct declaration",
        ));
    }
    refuse_unconstructible_form(input, container, constructed)?;
    let struct_shape = matches!(&container.data, Data::Struct(..));
    let tagged_enum = matches!(&container.data, Data::Enum(..))
        && matches!(
            container.attrs.tag(),
            serde_derive_internals::attr::TagType::External
                | serde_derive_internals::attr::TagType::Internal { .. }
                | serde_derive_internals::attr::TagType::Adjacent { .. }
        );
    if !input.generics.params.is_empty() && !struct_shape && !tagged_enum {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "generic enum source declarations require explicit capability coverage",
        ));
    }
    if let Data::Enum(variants) = &container.data {
        if constructed {
            return enum_constructed(input, container, variants, error_name, contract, borrowed);
        }
        if matches!(
            container.attrs.tag(),
            serde_derive_internals::attr::TagType::Adjacent { .. }
        ) {
            return super::adjacent_enum_source::adjacent_enum_source(
                input, container, variants, error_name, contract,
            );
        }
        if matches!(
            container.attrs.tag(),
            serde_derive_internals::attr::TagType::Internal { .. }
        ) {
            return super::internal_enum_source::internal_enum_source(
                input, container, variants, error_name, contract,
            );
        }
        return super::external_enum_source::external_enum_source(
            input, container, variants, error_name, contract,
        );
    }
    if let Data::Struct(style, fields) = &container.data
        && (container.attrs.transparent() || matches!(style, Style::Newtype))
    {
        if constructed {
            return if matches!(contract, SourceModelContract::Buffered) {
                super::newtype_constructed_source::newtype_constructed_buffered(
                    input, fields, error_name,
                )
            } else {
                super::newtype_constructed_source::newtype_constructed_source(
                    input, fields, error_name,
                )
            };
        }
        return super::newtype_source::newtype_source(
            input,
            fields,
            error_name,
            container.attrs.transparent(),
            contract,
        );
    }
    let Data::Struct(Style::Struct, fields) = &container.data else {
        return Err(syn::Error::new_spanned(
            input,
            "source representation requires explicit capability coverage",
        ));
    };
    if constructed {
        return named_constructed(input, container, fields, error_name, contract, borrowed);
    }
    let declaration =
        super::named_source::named_source(input, container, fields, error_name, contract)?;
    match designated {
        Some(key) => {
            let member = super::designated_member_source::designated_member_source(
                input, fields, error_name, key,
            )?;
            Ok(quote! { #declaration #member })
        }
        None => Ok(declaration),
    }
}

/// The constructed named struct of one contract.
fn named_constructed(
    input: &DeriveInput,
    container: &Container<'_>,
    fields: &[Field<'_>],
    error_name: &Ident,
    contract: SourceModelContract,
    borrowed: bool,
) -> syn::Result<TokenStream> {
    if matches!(contract, SourceModelContract::Buffered) {
        super::named_constructed_source::named_constructed_buffered(
            input, container, fields, error_name, borrowed,
        )
    } else {
        super::named_constructed_source::named_constructed_source(
            input, container, fields, error_name, borrowed,
        )
    }
}

/// Refuses the constructed option on a declaration form that the construction does not cover yet.
fn refuse_unconstructible_form(
    input: &DeriveInput,
    container: &Container<'_>,
    constructed: bool,
) -> syn::Result<()> {
    let named_struct =
        matches!(&container.data, Data::Struct(Style::Struct, _)) && !container.attrs.transparent();
    let newtype_struct = matches!(&container.data, Data::Struct(..))
        && (container.attrs.transparent()
            || matches!(&container.data, Data::Struct(Style::Newtype, _)));
    let tagged_enum = matches!(&container.data, Data::Enum(..))
        && matches!(
            container.attrs.tag(),
            serde_derive_internals::attr::TagType::Internal { .. }
                | serde_derive_internals::attr::TagType::External
                | serde_derive_internals::attr::TagType::Adjacent { .. }
        );
    if constructed && !(named_struct || newtype_struct || tagged_enum) {
        return Err(syn::Error::new_spanned(
            input,
            "constructed source capability is not covered for this declaration form",
        ));
    }
    Ok(())
}

/// The constructed enum of one contract: an external label names a variant, an internal tag selects one.
fn enum_constructed(
    input: &DeriveInput,
    container: &Container<'_>,
    variants: &[Variant<'_>],
    error_name: &Ident,
    contract: SourceModelContract,
    borrowed: bool,
) -> syn::Result<TokenStream> {
    if matches!(
        container.attrs.tag(),
        serde_derive_internals::attr::TagType::External
    ) {
        super::external_constructed_source::external_constructed_source(
            input, container, variants, error_name, contract,
        )
    } else if matches!(
        container.attrs.tag(),
        serde_derive_internals::attr::TagType::Adjacent { .. }
    ) {
        super::adjacent_constructed_source::adjacent_constructed_source(
            input, container, variants, error_name, contract,
        )
    } else {
        super::internal_constructed_source::internal_constructed_source(
            input, container, variants, error_name, contract, borrowed,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::expand_source;

    #[test]
    fn unsupported_source_hooks_fail_capability_coverage() {
        for declaration in [
            "#[wire_source(error = Failure, borrowed)] struct Model { value: u8 }",
            "#[wire_source(error = Failure, constructed, borrowed, borrowed)] struct Model { value: u8 }",
            "#[wire_source(error = Failure, constructed, borrowed)] struct Model(u8);",
            "#[wire_source(error = Failure, constructed, borrowed)] enum Model { One(u8) }",
            "#[wire_source(error = Failure)] #[serde(try_from = \"Other\")] struct Model { value: u8 }",
            "#[wire_source(error = Failure)] #[serde(default)] struct Model { optional: Option<u16> }",
            "#[wire_source(error = Failure)] #[serde(default = \"configured_default\")] struct Model { optional: Option<u16> }",
            "#[wire_source(error = Failure)] struct Model { #[serde(default = \"configured_field\")] value: u8 }",
            "#[wire_source(error = Failure)] struct Model { #[serde(deserialize_with = \"custom\")] value: u8 }",
            "#[wire_source(error = Failure)] struct Model { #[serde(alias = \"other\")] value: u8 }",
            "#[wire_source(error = Failure)] struct Model<'a> { value: &'a u8 }",
            "#[wire_source(error = Failure)] struct Model { #[wire_source(model = u8, model = u16)] value: u8 }",
            "#[wire_source(error = Failure)] struct Model { #[wire_source(unknown)] value: u8 }",
            "#[wire_source(error = Failure)] struct Model { #[wire_source(model = u8)] #[serde(deserialize_with = \"custom\")] value: u8 }",
            "#[wire_source(error = Failure)] enum Model<'a> { One(&'a u8) }",
            "#[wire_source(error = Failure)] enum Model<'a> { One { value: &'a u8 } }",
            "#[wire_source(error = Failure, constructed)] #[serde(tag = \"kind\", content = \"value\")] enum Model { One }",
            "#[wire_source(error = Failure, constructed)] #[serde(tag = \"kind\", content = \"value\")] enum Model { One { value: u8 } }",
            "#[wire_source(error = Failure, constructed)] #[serde(tag = \"kind\", content = \"value\")] enum Model { One(u8, u8) }",
            "#[wire_source(error = Failure, constructed)] #[serde(tag = \"kind\", content = \"value\")] enum Model<T> { One(T) }",
        ] {
            let input = syn::parse_str(declaration).unwrap();
            assert!(expand_source(&input).is_err(), "{declaration}");
        }
    }

    #[test]
    fn constructed_named_structs_can_project_borrowed_under_both_contracts() {
        for declaration in [
            "#[wire_source(error = Failure, constructed, borrowed, buffered_error = BufferedFailure)] struct Model { value: u8 }",
            "#[wire_source(error = Failure, constructed, borrowed, buffered_error = BufferedFailure)] struct Model<T> { value: T }",
        ] {
            let input = syn::parse_str(declaration).unwrap();
            assert!(expand_source(&input).is_ok(), "{declaration}");
        }
    }

    #[test]
    fn constructed_internal_enums_can_project_borrowed_under_both_contracts() {
        let input = syn::parse_str::<syn::DeriveInput>(
            "#[wire_source(error = Failure, constructed, borrowed, buffered_error = BufferedFailure)] #[serde(tag = \"kind\")] enum Model { Unit, Named { #[wire_source(model = u8)] value: u8 }, Child(Other) }",
        ).unwrap();
        assert!(expand_source(&input).is_ok());
    }

    #[test]
    fn constructed_adjacent_newtype_declarations_are_accepted_under_both_contracts() {
        let input = syn::parse_str::<syn::DeriveInput>(
            "#[wire_source(error = Failure, constructed, buffered_error = BufferedFailure)] #[serde(tag = \"kind\", content = \"value\")] enum Model { One(u8), Two(u16) }",
        )
        .unwrap();
        assert!(expand_source(&input).is_ok());
    }

    #[test]
    fn generic_external_enum_declarations_are_accepted() {
        for declaration in [
            "#[wire_source(error = Failure)] enum Model<T> { One(T), Two { value: T }, Three }",
            "#[wire_source(error = Failure)] enum Model<T> { One { value: u8, #[serde(skip)] marker: std::marker::PhantomData<T> } }",
            "#[wire_source(error = Failure)] enum Model<'a> { One { value: u8, #[serde(skip)] marker: std::marker::PhantomData<&'a ()> } }",
            "#[wire_source(error = Failure)] enum Model<const N: usize> { One([u8; N]) }",
            "#[wire_source(error = Failure)] #[serde(tag = \"kind\")] enum Model<T> { One { value: T }, Two }",
        ] {
            let input = syn::parse_str::<syn::DeriveInput>(declaration).unwrap();
            assert!(expand_source(&input).is_ok(), "{declaration}");
        }
    }

    #[test]
    fn generic_named_source_declarations_are_accepted() {
        let input = syn::parse_str::<syn::DeriveInput>(
            "#[wire_source(error = Failure)] struct Model<T> { value: T }",
        )
        .unwrap();
        assert!(expand_source(&input).is_ok());
        let newtype = syn::parse_str::<syn::DeriveInput>(
            "#[wire_source(error = Failure)] #[serde(transparent)] struct Model<T>(T);",
        )
        .unwrap();
        assert!(expand_source(&newtype).is_ok());
    }
}
