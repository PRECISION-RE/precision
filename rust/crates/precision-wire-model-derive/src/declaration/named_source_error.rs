use proc_macro2::TokenStream;
use quote::quote;
use syn::{Generics, Ident, Visibility};

pub(super) fn named_source_error(
    name: &Ident,
    visibility: &Visibility,
    error_name: &Ident,
    generics: &Generics,
    variants: &[TokenStream],
) -> TokenStream {
    let (implementation, _, conditions) = generics.split_for_impl();
    quote! {
        #[doc = concat!("Source declaration failures for ", stringify!(#name), ".")]
        #[derive(::std::fmt::Debug, ::thiserror::Error)]
        #visibility enum #error_name #implementation #conditions {
            #[doc = "Original field-name projection protocol failure."]
            #[error("source field name projection failed")]
            Projection(#[source] ::precision_wire_model::ProjectionError),
            #[doc = "A required declared field is absent."]
            #[error("required source field {field} is missing")]
            Missing { #[doc = "Static Deserialize field name."] field: &'static str },
            #[doc = "A declared field occurs more than once."]
            #[error("source field {field} is duplicated")]
            Duplicate { #[doc = "Static Deserialize field name."] field: &'static str },
            #[doc = "A denied field is not in the declaration."]
            #[error("unknown source member has {decoded_bytes} decoded UTF-8 bytes")]
            Unknown { #[doc = "Complete decoded name length without ownership."] decoded_bytes: usize },
            #[doc = "A positional representation contains an extra field."]
            #[error("positional source field {index} exceeds declared arity {expected_fields}")]
            UnexpectedElement {
                #[doc = "Number of declared positional fields."] expected_fields: usize,
                #[doc = "Index of the first extra positional field."] index: usize,
            },
            #[doc = "A positional representation omits a required field slot."]
            #[error("positional source has {actual_fields} fields, expected {expected_fields}")]
            MissingElement {
                #[doc = "Number of declared positional fields."] expected_fields: usize,
                #[doc = "Number of supplied positional fields."] actual_fields: usize,
            },
            #(#variants)*
        }
    }
}
