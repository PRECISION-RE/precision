use proc_macro2::TokenStream;
use quote::quote;
use serde_derive_internals::ast::{Container, Data, Style};
use serde_derive_internals::{Ctxt, Derive};
use syn::DeriveInput;

use super::attribute_capability::attribute_capability;
use super::enum_projection::enum_projection;
use super::field_projection::{field_projection, represented_field_projection};
use super::newtype_projection::newtype_projection;
use super::object_projection::object_projection;
use super::projection_generics::{
    flattened_newtype_types, implied_reference_bounds, participating_field_types,
    projection_generics,
};
use super::source_declaration::source_declaration;
use super::view_projection::view_projection;
use super::wire_options::WireOptions;

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let options = WireOptions::parse(&input.attrs)?;
    let context = Ctxt::new();
    let container = Container::from_ast(
        &context,
        input,
        Derive::Serialize,
        &syn::parse_quote!(__precision_wire_private),
    );
    context.check()?;
    let container = container
        .ok_or_else(|| syn::Error::new_spanned(input, "invalid Serde wire declaration"))?;
    let supported_attributes: &[&str] = match &container.data {
        Data::Enum(_) => &[
            "deny_unknown_fields",
            "rename",
            "rename_all",
            "tag",
            "content",
            "untagged",
        ],
        Data::Struct(_, _) if options.source.is_some() => {
            &["deny_unknown_fields", "rename", "rename_all", "try_from"]
        }
        Data::Struct(_, _) => &["deny_unknown_fields", "rename", "rename_all", "transparent"],
    };
    attribute_capability(&input.attrs, supported_attributes)?;
    let participating = participating_field_types(&container.data);
    let flattened = flattened_newtype_types(&container.data, container.attrs.tag());
    let implied = implied_reference_bounds(&container.data);
    let generics = projection_generics(
        &input.ident,
        &input.generics,
        &participating,
        &flattened,
        &implied,
    );
    let name = &input.ident;
    let visibility = &input.vis;
    let projection = match &container.data {
        Data::Struct(style, fields)
            if container.attrs.transparent() || matches!(style, Style::Newtype) =>
        {
            newtype_projection(name, &generics, fields)?
        }
        Data::Struct(Style::Struct, fields) => {
            let members = fields
                .iter()
                .map(field_projection)
                .collect::<syn::Result<Vec<_>>>()?;
            let represented = fields
                .iter()
                .map(represented_field_projection)
                .collect::<syn::Result<Vec<_>>>()?;
            object_projection(
                name,
                &generics,
                &quote! { #(#members)* },
                &quote! { #(#represented)* },
            )
        }
        Data::Enum(variants) => enum_projection(&container, variants, &generics)?,
        Data::Struct(..) => {
            return Err(syn::Error::new_spanned(
                input,
                "struct representation requires explicit wire coverage",
            ));
        }
    };
    let borrowed = view_projection(name, &options.view, visibility, &generics);
    let source = source_declaration(input, &container, options.source.as_ref())?;
    Ok(quote! { #source #projection #borrowed })
}

#[cfg(test)]
mod tests {
    use super::expand;

    #[test]
    fn unsupported_declarations_fail_capability_coverage() {
        for source in [
            "#[wire(view = View)] enum Model { One(u8, u8) }",
            "#[wire(view = View)] enum Model { One, Two(u8, u8) }",
            "#[wire(view = View)] struct Model(u8, u8);",
            "struct Model { value: u8 }",
            "#[wire(view = View)] #[serde(try_from = \"Wire\")] struct Model { value: u8 }",
            "#[wire(view = View, source = Wire)] struct Model { value: u8 }",
            "#[wire(view = View, source = Wire)] #[serde(try_from = \"Other\")] struct Model { value: u8 }",
            "#[wire(view = View, source = Wire)] #[serde(try_from = \"Wire\")] struct Model(u8);",
            "#[wire(view = View, source = Wire)] #[serde(tag = \"kind\", try_from = \"Wire\")] enum Model { One { value: u8 } }",
            "#[wire(view = View)] #[serde(transparent)] struct Model { first: u8, second: u8 }",
            "#[wire(view = View)] struct Model { #[serde(flatten)] value: u8 }",
            "#[wire(view = View)] struct Model { #[serde(serialize_with = \"custom\")] value: u8 }",
            "#[wire(view = View)] struct Model { #[serde(with = \"custom\")] value: u8 }",
            "#[wire(view = View)] struct Model { #[serde(with = \"decimal_string\")] value: u8 }",
            "#[wire(view = View)] #[serde(transparent)] struct Model(#[serde(with = \"custom\")] u64);",
            "#[wire(view = View)] struct Model { #[serde(skip_serializing_if = \"custom\")] value: u8 }",
            "#[wire(view = View)] struct Model { #[serde(default = \"custom\")] value: u8 }",
            "#[wire(view = View)] #[serde(tag = \"kind\")] struct Model { value: u8 }",
            "#[wire(view = View)] #[serde(tag = \"kind\")] enum Model { One(#[serde(skip)] u8) }",
            "#[wire(view = View)] #[serde(tag = \"kind\")] enum Model { One { #[serde(serialize_with = \"custom\")] field: u8 } }",
            "#[wire(view = View)] #[serde(untagged)] enum Model { One }",
            "#[wire(view = View)] #[serde(untagged)] enum Model { One(u8, u8) }",
        ] {
            assert!(
                expand(&syn::parse_str(source).unwrap()).is_err(),
                "{source}"
            );
        }
    }

    #[test]
    fn lifetime_and_const_parameters_are_accepted() {
        for source in [
            "#[wire(view = View)] struct Model<'a> { value: &'a str }",
            "#[wire(view = View)] struct Model<const N: usize> { value: [u8; N] }",
        ] {
            assert!(expand(&syn::parse_str(source).unwrap()).is_ok(), "{source}");
        }
    }

    #[test]
    fn adjacent_declarations_are_accepted() {
        let input = syn::parse_quote! {
            #[wire(view = View)]
            #[serde(tag = "kind", content = "value")]
            enum Model {
                One { field: u8 },
            }
        };
        assert!(expand(&input).is_ok());
    }

    #[test]
    fn audited_field_attributes_are_accepted_from_the_actual_declaration() {
        let input = syn::parse_quote! {
            #[wire(view = View)]
            #[serde(deny_unknown_fields)]
            struct Model {
                #[serde(rename = "named")]
                value: u8,
                #[serde(default, skip_serializing_if = "Option::is_none")]
                optional: Option<u8>,
                #[serde(default, skip_serializing_if = "Vec::is_empty")]
                sequence: Vec<u8>,
                #[serde(skip)]
                ignored: (),
            }
        };
        assert!(expand(&input).is_ok());
    }

    #[test]
    fn serde_rejects_invalid_names_before_wire_expansion() {
        for source in [
            "#[wire(view = View)] #[serde(rename_all = \"invalid\")] struct Model { value: u8 }",
            "#[wire(view = View)] struct Model { #[serde(rename = \"a\", rename = \"b\")] value: u8 }",
        ] {
            assert!(
                expand(&syn::parse_str(source).unwrap()).is_err(),
                "{source}"
            );
        }
    }
}
