use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::{Container, Variant};
use serde_derive_internals::attr::TagType;
use syn::{DeriveInput, Ident};

use super::external_source_variants::{ExternalNames, ExternalSourceVariants};
use super::source_model_contract::SourceModelContract;
use super::source_parameters;

/// The envelope that presents the selected payload under its emitted name.
fn envelope_item(envelope: &Ident) -> TokenStream {
    quote! {
        #[derive(::std::fmt::Debug, ::bon::Builder)]
        struct #envelope<'value> {
            name: &'static str,
            value: &'value dyn ::precision_wire_model::WireValue,
        }
        impl ::precision_wire_model::WireValue for #envelope<'_> {
            fn visit_root(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                visitor(::precision_wire_model::WireNode::Object(self))
            }
        }
        impl ::precision_wire_model::WireObject for #envelope<'_> {
            fn visit_members(&self, visitor: &mut ::precision_wire_model::MemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                ::precision_wire_model::visit_child(self.value, &mut |node| visitor(::precision_wire_model::WireText::Utf8(self.name), node))
            }
            fn visit_represented_members(&self, visitor: &mut ::precision_wire_model::RepresentedMemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                visitor(::precision_wire_model::WireText::Utf8(self.name), self.value)
            }
        }
    }
}

/// The declared error enum: the fixed external failures, then each payload's conversion failure.
fn error_declaration(
    name: &Ident,
    visibility: &syn::Visibility,
    error_name: &Ident,
    generics: &syn::Generics,
    failures: &[TokenStream],
) -> TokenStream {
    let (implementation, _, conditions) = generics.split_for_impl();
    quote! {
        #[doc = concat!("External source declaration failures for ", stringify!(#name), ".")]
        #[derive(::std::fmt::Debug, ::thiserror::Error)]
        #visibility enum #error_name #implementation #conditions {
            #[doc = "Original variant-name projection protocol failure."]
            #[error("external variant name projection failed")]
            Projection(#[source] ::precision_wire_model::ProjectionError),
            #[doc = "Original unit variant text projection failure."]
            #[error("external unit variant text projection failed")]
            UnitText(#[source] ::precision_wire_model::ScalarSourceError),
            #[doc = "No variant identity was supplied."]
            #[error("external enum source contains no variant")]
            MissingVariant,
            #[doc = "More than one external variant member was supplied."]
            #[error("external enum source contains an extra member")]
            UnexpectedMember,
            #[doc = "A variant identity is absent from the declaration."]
            #[error("unknown external variant has {decoded_bytes} decoded UTF-8 bytes")]
            Unknown { #[doc = "Complete decoded identity length without ownership."] decoded_bytes: usize },
            #[doc = "A non-unit variant was supplied without its payload."]
            #[error("external variant {variant} requires a payload")]
            MissingPayload { #[doc = "Static declared Deserialize variant name."] variant: &'static str },
            #[doc = "A unit variant object has a non-null payload."]
            #[error("external unit variant {variant} has an invalid payload")]
            UnitPayload {
                #[doc = "Static declared Deserialize variant name."] variant: &'static str,
                #[doc = "Original structural mismatch."] #[source] source: ::precision_wire_model::SourceShapeError,
            },
            #(#failures)*
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn external_enum_source(
    input: &DeriveInput,
    container: &Container<'_>,
    variants: &[Variant<'_>],
    error_name: &Ident,
    contract: SourceModelContract,
) -> syn::Result<TokenStream> {
    if !matches!(container.attrs.tag(), TagType::External) {
        return Err(syn::Error::new_spanned(
            input,
            "tagged source representation requires explicit capability coverage",
        ));
    }
    let name = &input.ident;
    let visibility = &input.vis;
    let infix = match contract {
        SourceModelContract::Direct => "",
        SourceModelContract::Buffered => "Buffered",
    };
    let envelope = format_ident!("__{}{}SourceEnvelope", name, infix);
    let error_path = source_parameters::error_path(error_name, &input.generics);
    let names = ExternalNames {
        error_name,
        error_path: &error_path,
        envelope: &envelope,
        contract,
    };
    let mut generated = ExternalSourceVariants::default();
    for (index, variant) in variants.iter().enumerate() {
        generated.push(input, container, &names, index, variant)?;
    }
    let ExternalSourceVariants {
        declarations,
        mut failures,
        classification,
        diagnostic_traversal,
        text,
        members,
        replay,
        predicates,
    } = generated;
    let unused = source_parameters::unused_parameters(&input.generics, &failures);
    let phantom_classification = if unused.is_empty() {
        TokenStream::new()
    } else {
        quote! { #error_path::Parameter(never, _) => match *never {}, }
    };
    if !unused.is_empty() {
        failures.push(source_parameters::phantom_variant(&unused));
    }
    let source_generics = source_parameters::source_bounds(&input.generics, predicates);
    let (source_implementation, source_arguments, source_conditions) =
        source_generics.split_for_impl();
    let error_generics = source_parameters::error_generics(&source_generics);
    let error_enum = error_declaration(name, visibility, error_name, &error_generics, &failures);
    let retained_declaration = (!failures.is_empty()).then(|| quote! { let mut retained: ::std::option::Option<::precision_wire_model::SourceOccurrence<'_>> = ::std::option::Option::None; });
    let envelope_declaration = (!failures.is_empty()).then(|| envelope_item(&envelope));
    let model_trait = contract.model_trait();
    let method = contract.method();
    let classification_method = match contract {
        SourceModelContract::Direct => format_ident!("classify_source_failure"),
        SourceModelContract::Buffered => format_ident!("classify_buffered_failure"),
    };
    let traversal_method = match contract {
        SourceModelContract::Direct => format_ident!("visit_source_failure_diagnostics"),
        SourceModelContract::Buffered => format_ident!("visit_buffered_failure_diagnostics"),
    };
    let source_input = contract.input();
    let structure = contract.structure();
    Ok(quote! {
        #(#declarations)*
        #error_enum
        #envelope_declaration
        impl #source_implementation #model_trait for #name #source_arguments #source_conditions {
            type Error = ::precision_wire_model::ObjectModelError<#error_path>;
            fn #classification_method(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass {
                source.classify(|source| match source {
                    #error_path::Projection(_) => ::precision_wire_model::SourceFailureClass::Operational,
                    #error_path::UnitText(source) => <::std::string::String as ::precision_wire_model::SourceModel>::classify_source_failure(source),
                    #error_path::MissingVariant | #error_path::UnexpectedMember | #error_path::Unknown { .. }
                    | #error_path::MissingPayload { .. } | #error_path::UnitPayload { .. } => ::precision_wire_model::SourceFailureClass::SemanticRejection,
                    #(#classification)*
                    #phantom_classification
                })
            }
            fn #traversal_method(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                source.visit_diagnostics(|source, visitor| match source {
                    #error_path::Projection(_) | #error_path::MissingVariant | #error_path::UnexpectedMember | #error_path::Unknown { .. }
                    | #error_path::MissingPayload { .. } | #error_path::UnitPayload { .. } => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
                    #error_path::UnitText(source) => <::std::string::String as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics(source, visitor),
                    #(#diagnostic_traversal)*
                    #phantom_classification
                }, visitor)
            }
            fn #method(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: #source_input, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                let context = operation.context();
                if ::precision_wire_model::projection_checkpoint()?.is_break() {
                    return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
                }
                #structure
                match source {
                    ::precision_wire_model::SourceNode::Text(label) => {
                        #(#text)*
                        ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #error_path::Unknown { decoded_bytes: label.utf8_len() } })
                    }
                    ::precision_wire_model::SourceNode::Object(object) => {
                        let mut selected = ::std::option::Option::None;
                        #retained_declaration
                        let outcome = ::precision_wire_model::visit_source_member_occurrences_in(context, object, &mut |label, _occurrence, node| {
                            if selected.is_some() { return ::std::result::Result::Err(#error_path::UnexpectedMember); }
                            #(#members)*
                            ::std::result::Result::Err(#error_path::Unknown { decoded_bytes: label.utf8_len() })
                        })?;
                        if outcome == ::precision_wire_model::Projection::Stopped {
                            return ::std::result::Result::Ok(outcome);
                        }
                        match selected {
                            #(#replay)*
                            ::std::option::Option::None => ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #error_path::MissingVariant }),
                            _ => unreachable!("selected index comes from the declared variant branches"),
                        }
                    }
                    _ => ::std::result::Result::Err(::precision_wire_model::SourceShapeError::MismatchChoices {
                        expected: &[::precision_wire_model::SourceShape::Text, ::precision_wire_model::SourceShape::Object], found: source.shape(),
                    }.into()),
                }
            }
        }
    })
}
