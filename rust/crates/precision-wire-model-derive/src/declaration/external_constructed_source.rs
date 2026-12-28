use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote};
use serde_derive_internals::ast::{Container, Style, Variant};
use syn::{DeriveInput, Generics, Ident, Visibility};

use super::attribute_capability::attribute_capability;
use super::internal_constructed_source::snake_case;
use super::named_constructed_source::{constructed_body, constructed_members};
use super::named_source_error::named_source_error;
use super::source_field_type::source_field_type;
use super::source_model_contract::SourceModelContract;

/// The generated pieces of one externally tagged enum, filled variant by variant.
#[derive(Default)]
struct ExternalArms {
    /// Text-label arms, tried in declaration order.
    text: Vec<TokenStream>,
    /// Object-member arms, tried in declaration order for the one member the object names.
    members: Vec<TokenStream>,
    /// The payload failure variants of the declared error enum.
    failures: Vec<TokenStream>,
    classification: Vec<TokenStream>,
    diagnostic_traversal: Vec<TokenStream>,
    /// The named payload construction functions and their error enums.
    declarations: Vec<TokenStream>,
}

/// The variant under construction and the names its generated arms refer to.
struct VariantContext<'a, 'source> {
    container: &'a Container<'source>,
    name: &'a Ident,
    visibility: &'a Visibility,
    error_name: &'a Ident,
    contract: SourceModelContract,
    variant: &'a Variant<'source>,
}

/// Typed construction of an externally tagged enum, through one contract.
///
/// A text label names a unit variant. An object names exactly one variant member: a unit variant
/// takes a null payload, a newtype variant constructs its field, and a named variant constructs its
/// fields through the same member pass as a named struct. Every other node is a shape refusal.
pub(super) fn external_constructed_source(
    input: &DeriveInput,
    container: &Container<'_>,
    variants: &[Variant<'_>],
    error_name: &Ident,
    contract: SourceModelContract,
) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "constructed source declarations are not covered for generic declarations",
        ));
    }
    let name = &input.ident;
    let mut arms = ExternalArms::default();
    for variant in variants
        .iter()
        .filter(|variant| !variant.attrs.skip_deserializing())
    {
        attribute_capability(&variant.original.attrs, &["rename"])?;
        let context = VariantContext {
            container,
            name,
            visibility: &input.vis,
            error_name,
            contract,
            variant,
        };
        match variant.style {
            Style::Unit => unit_arms(&context, &mut arms),
            Style::Newtype => newtype_arms(&context, &mut arms)?,
            Style::Struct => named_arms(&context, &mut arms)?,
            Style::Tuple => {
                return Err(syn::Error::new_spanned(
                    variant.original,
                    "constructed external enum covers unit, newtype and named variants only",
                ));
            }
        }
    }
    let error_declaration = error_declaration(name, &input.vis, error_name, &arms.failures);
    let body = body(name, error_name, &arms);
    let impls = contract_impls(
        name,
        error_name,
        contract,
        &body,
        &arms.classification,
        &arms.diagnostic_traversal,
    );
    let declarations = &arms.declarations;
    Ok(quote! {
        #error_declaration
        #(#declarations)*
        #impls
    })
}

/// The arms of a unit variant: its label, and a null payload in the object form.
fn unit_arms(context: &VariantContext<'_, '_>, arms: &mut ExternalArms) {
    let VariantContext {
        name,
        error_name,
        variant,
        ..
    } = *context;
    let variant_name = &variant.ident;
    let decoded = variant.attrs.name().deserialize_name();
    arms.text.push(quote! {
        let matched = match label.try_equals_in(#decoded, context)? {
            ::std::ops::ControlFlow::Continue(matched) => matched,
            ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
        };
        if matched {
            return ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(#name::#variant_name));
        }
    });
    arms.members.push(quote! {
        let matched = match label.try_equals_in(#decoded, context).map_err(#error_name::Projection)? {
            ::std::ops::ControlFlow::Continue(matched) => matched,
            ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
        };
        if matched {
            if !matches!(node, ::precision_wire_model::SourceNode::Null) {
                return ::std::result::Result::Err(#error_name::UnitPayload {
                    variant: #decoded,
                    source: ::precision_wire_model::SourceShapeError::Mismatch {
                        expected: ::precision_wire_model::SourceShape::Null,
                        found: node.shape(),
                    },
                });
            }
            selected = ::std::option::Option::Some(#name::#variant_name);
            return ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()));
        }
    });
}

/// The arms of a newtype variant: its label names a payload that the text form does not carry, and its
/// object member constructs the field through the contract's model.
fn newtype_arms(context: &VariantContext<'_, '_>, arms: &mut ExternalArms) -> syn::Result<()> {
    let VariantContext {
        name,
        error_name,
        contract,
        variant,
        ..
    } = *context;
    let [field] = variant.fields.as_slice() else {
        return Err(syn::Error::new_spanned(
            variant.original,
            "newtype source variant requires one field",
        ));
    };
    attribute_capability(&field.original.attrs, &[])?;
    let variant_name = &variant.ident;
    let decoded = variant.attrs.name().deserialize_name();
    let failure = format_ident!("Payload{}", variant_name);
    let model = contract.field_model(source_field_type(field)?);
    arms.text.push(missing_payload(&decoded, error_name));
    arms.members.push(quote! {
        let matched = match label.try_equals_in(#decoded, context).map_err(#error_name::Projection)? {
            ::std::ops::ControlFlow::Continue(matched) => matched,
            ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
        };
        if matched {
            let mut value = ::std::option::Option::None;
            if ::precision_wire_model::construct_model_member_into::<#model, _>(
                operation, &_occurrence, &mut value,
                |source| #error_name::#failure { source: ::std::boxed::Box::new(source) },
            )? == ::precision_wire_model::Projection::Stopped {
                return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
            }
            let value = value.expect("accepted payload owns its value");
            selected = ::std::option::Option::Some(#name::#variant_name(value));
            return ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()));
        }
    });
    arms.failures.push(quote! {
        #[doc = concat!("Original ", #decoded, " payload construction cause.")]
        #[error("external variant payload construction failed")]
        #failure {
            #[doc = "Typed payload construction or projection failure."]
            #[source] source: ::std::boxed::Box<::precision_wire_model::ModelProjectionError<<#model as ::precision_wire_model::SourceModel>::Error>>,
        },
    });
    arms.classification.push(quote! {
        #error_name::#failure { source } => source.classify(<#model as ::precision_wire_model::SourceModel>::classify_source_failure),
    });
    arms.diagnostic_traversal.push(quote! {
        #error_name::#failure { source } => source.visit_diagnostics(<#model as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
    });
    Ok(())
}

/// The arms of a named variant: its label names a payload that the text form does not carry, and its
/// object member constructs the variant's fields through the named member pass.
fn named_arms(context: &VariantContext<'_, '_>, arms: &mut ExternalArms) -> syn::Result<()> {
    let VariantContext {
        container,
        name,
        visibility,
        error_name,
        contract,
        variant,
    } = *context;
    let variant_name = &variant.ident;
    let decoded = variant.attrs.name().deserialize_name();
    let failure = format_ident!("Payload{}", variant_name);
    let payload_error = format_ident!("{}{}Payload", error_name, variant_name);
    let function = format_ident!(
        "__construct__{}__{}{}",
        snake_case(&name.to_string()),
        snake_case(&variant_name.to_string()),
        if matches!(contract, SourceModelContract::Buffered) {
            "__buffered"
        } else {
            ""
        }
    );
    // The payload's member pass always reads buffered fields, as the internal named payloads do.
    let members = constructed_members(
        container,
        &variant.fields,
        &quote! { #payload_error },
        SourceModelContract::Buffered,
    )?;
    arms.declarations.push(named_source_error(
        name,
        visibility,
        &payload_error,
        &Generics::default(),
        &members.variants,
    ));
    let body = constructed_body(
        &members,
        &quote! { #payload_error },
        (&quote! { source }, &quote! { source }),
        &quote! { #name::#variant_name },
        &quote! { #name },
        false,
    );
    arms.declarations.push(quote! {
        fn #function(construction_context: ::precision_wire_model::ConstructionContext<'_, '_, '_>, source: ::precision_wire_model::SourceNode<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), #name>, ::precision_wire_model::ObjectModelError<#payload_error>> {
            #body
        }
    });
    arms.text.push(missing_payload(&decoded, error_name));
    arms.members.push(quote! {
        let matched = match label.try_equals_in(#decoded, context).map_err(#error_name::Projection)? {
            ::std::ops::ControlFlow::Continue(matched) => matched,
            ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
        };
        if matched {
            let ::std::ops::ControlFlow::Continue(value) = #function(construction_context, node)
                .map_err(|source| #error_name::#failure { source: ::std::boxed::Box::new(source) })? else { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); };
            selected = ::std::option::Option::Some(value);
            return ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()));
        }
    });
    arms.failures.push(quote! {
        #[doc = concat!("Original ", #decoded, " payload construction cause.")]
        #[error("external variant payload construction failed")]
        #failure {
            #[doc = "Typed named payload construction failure."]
            #[source] source: ::std::boxed::Box<::precision_wire_model::ObjectModelError<#payload_error>>,
        },
    });
    let classification = &members.classification;
    arms.classification.push(quote! {
        #error_name::#failure { source } => source.classify(|source| match source {
            #payload_error::Projection(_) => ::precision_wire_model::SourceFailureClass::Operational,
            #payload_error::Missing { .. } | #payload_error::Duplicate { .. } | #payload_error::Unknown { .. }
            | #payload_error::UnexpectedElement { .. } | #payload_error::MissingElement { .. } => ::precision_wire_model::SourceFailureClass::SemanticRejection,
            #(#classification)*
        }),
    });
    let traversal = &members.diagnostic_traversal;
    arms.diagnostic_traversal.push(quote! {
        #error_name::#failure { source } => source.visit_diagnostics(|field, visitor| match field {
            #payload_error::Projection(_) | #payload_error::Missing { .. } | #payload_error::Duplicate { .. } | #payload_error::Unknown { .. }
            | #payload_error::UnexpectedElement { .. } | #payload_error::MissingElement { .. } => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
            #(#traversal)*
        }, visitor),
    });
    Ok(())
}

/// The declared error enum: the fixed external failures, then each payload's construction failure.
fn error_declaration(
    name: &Ident,
    visibility: &Visibility,
    error_name: &Ident,
    failures: &[TokenStream],
) -> TokenStream {
    quote! {
        #[doc = concat!("External construction declaration failures for ", stringify!(#name), ".")]
        #[derive(::std::fmt::Debug, ::thiserror::Error)]
        #visibility enum #error_name {
            #[doc = "Original variant-name projection protocol failure."]
            #[error("external variant name projection failed")]
            Projection(#[source] ::precision_wire_model::ProjectionError),
            #[error("external enum source contains no variant")]
            MissingVariant,
            #[error("external enum source contains an extra member")]
            UnexpectedMember,
            #[error("external enum label has {decoded_bytes} decoded UTF-8 bytes and names no variant")]
            Unknown { decoded_bytes: usize },
            #[error("external variant {variant} requires a payload")]
            MissingPayload { variant: &'static str },
            #[error("external unit variant {variant} has an invalid payload")]
            UnitPayload {
                variant: &'static str,
                #[source] source: ::precision_wire_model::SourceShapeError,
            },
            #(#failures)*
        }
    }
}

/// The construction body over one source node: a text label, or an object with exactly one variant member.
fn body(name: &Ident, error_name: &Ident, arms: &ExternalArms) -> TokenStream {
    let text = &arms.text;
    let members = &arms.members;
    quote! {
        if ::precision_wire_model::projection_checkpoint()?.is_break() {
            return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
        }
        match source {
            ::precision_wire_model::SourceNode::Text(label) => {
                #(#text)*
                ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration {
                    source: #error_name::Unknown { decoded_bytes: label.utf8_len() },
                })
            }
            ::precision_wire_model::SourceNode::Object(object) => {
                let mut selected: ::std::option::Option<#name> = ::std::option::Option::None;
                let outcome = ::precision_wire_model::visit_source_member_occurrences_in(context, object, &mut |label, _occurrence, node| {
                    if selected.is_some() {
                        return ::std::result::Result::Err(#error_name::UnexpectedMember);
                    }
                    #(#members)*
                    ::std::result::Result::Err(#error_name::Unknown { decoded_bytes: label.utf8_len() })
                })?;
                if outcome == ::precision_wire_model::Projection::Stopped { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
                selected.map(::std::ops::ControlFlow::Continue).ok_or(::precision_wire_model::ObjectModelError::Declaration {
                    source: #error_name::MissingVariant,
                })
            }
            _ => ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Shape(
                ::precision_wire_model::SourceShapeError::MismatchChoices {
                    expected: &[
                        ::precision_wire_model::SourceShape::Text,
                        ::precision_wire_model::SourceShape::Object,
                    ],
                    found: source.shape(),
                },
            )),
        }
    }
}

/// The construction and projection impls of one contract over the body.
fn contract_impls(
    name: &Ident,
    error_name: &Ident,
    contract: SourceModelContract,
    body: &TokenStream,
    classification: &[TokenStream],
    diagnostic_traversal: &[TokenStream],
) -> TokenStream {
    let construct = quote! {
        let context = operation.context();
        let construction_context = operation.construction_context();
        let _ = construction_context;
        let outcome: ::std::result::Result<::std::ops::ControlFlow<(), Self>, ::precision_wire_model::ObjectModelError<#error_name>> = (|| { #body })();
        match outcome {
            ::std::result::Result::Err(source) => operation.fail(source).map(|_| ::std::ops::ControlFlow::Break(())),
            result => result,
        }
    };
    let classify = quote! {
        source.classify(|source| match source {
            #error_name::Projection(_) => ::precision_wire_model::SourceFailureClass::Operational,
            #error_name::MissingVariant | #error_name::UnexpectedMember | #error_name::Unknown { .. }
            | #error_name::MissingPayload { .. } | #error_name::UnitPayload { .. } => ::precision_wire_model::SourceFailureClass::SemanticRejection,
            #(#classification)*
        })
    };
    let traverse = quote! {
        source.visit_diagnostics(|source, visitor| match source {
            #error_name::Projection(_) | #error_name::MissingVariant | #error_name::UnexpectedMember | #error_name::Unknown { .. }
            | #error_name::MissingPayload { .. } | #error_name::UnitPayload { .. } => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
            #(#diagnostic_traversal)*
        }, visitor)
    };
    match contract {
        SourceModelContract::Direct => quote! {
            impl ::precision_wire_model::SourceConstruction for #name {
                type Value = Self;

                fn construct_direct(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ObjectModelError<#error_name>>, source: ::precision_wire_model::SourceNode<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, ::precision_wire_model::ObjectModelError<#error_name>> {
                    #construct
                }
            }
            impl ::precision_wire_model::SourceModel for #name {
                type Error = ::precision_wire_model::ObjectModelError<#error_name>;
                fn classify_source_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { #classify }
                fn visit_source_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #traverse }
                fn with_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::SourceNode<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                    let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::SourceConstruction>::construct_direct(operation, source)? else { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); };
                    ::std::result::Result::Ok(visitor(&value).into())
                }
            }
        },
        SourceModelContract::Buffered => quote! {
            impl ::precision_wire_model::BufferedSourceConstruction for #name {
                type Value = Self;

                fn construct_buffered(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ObjectModelError<#error_name>>, source: ::precision_wire_model::BufferedSource<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, ::precision_wire_model::ObjectModelError<#error_name>> {
                    let source = source.node();
                    #construct
                }
            }
            impl ::precision_wire_model::BufferedSourceModel for #name {
                type Error = ::precision_wire_model::ObjectModelError<#error_name>;
                fn classify_buffered_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { #classify }
                fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #traverse }
                fn with_buffered_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::BufferedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                    let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::BufferedSourceConstruction>::construct_buffered(operation, source)? else { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); };
                    ::std::result::Result::Ok(visitor(&value).into())
                }
            }
        },
    }
}

/// The text arm of a non-unit variant: its label names a payload that the text form does not carry.
fn missing_payload(decoded: &impl ToTokens, error_name: &Ident) -> TokenStream {
    quote! {
        let matched = match label.try_equals_in(#decoded, context)? {
            ::std::ops::ControlFlow::Continue(matched) => matched,
            ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
        };
        if matched {
            return ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration {
                source: #error_name::MissingPayload { variant: #decoded },
            });
        }
    }
}
