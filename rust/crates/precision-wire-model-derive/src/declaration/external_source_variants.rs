use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::{Container, Style, Variant};
use syn::{DeriveInput, Ident, WherePredicate, parse_quote};

use super::attribute_capability::attribute_capability;
use super::named_source::{named_source, refuse_borrowed_fields};
use super::named_source_fields::declaration_predicates;
use super::source_field_type::source_field_type;
use super::source_model_contract::SourceModelContract;
use super::source_parameters;

/// The names an external enum's generated code refers to.
pub(super) struct ExternalNames<'a> {
    /// The declared error enum, named in declarations.
    pub(super) error_name: &'a Ident,
    /// The error enum with its declaration arguments, named in expressions.
    pub(super) error_path: &'a TokenStream,
    /// The envelope that carries the selected payload's name.
    pub(super) envelope: &'a Ident,
    /// The source contract the generated impl and its payloads follow.
    pub(super) contract: SourceModelContract,
}

#[derive(Default)]
pub(super) struct ExternalSourceVariants {
    pub(super) declarations: Vec<TokenStream>,
    pub(super) failures: Vec<TokenStream>,
    pub(super) classification: Vec<TokenStream>,
    pub(super) diagnostic_traversal: Vec<TokenStream>,
    pub(super) text: Vec<TokenStream>,
    pub(super) members: Vec<TokenStream>,
    pub(super) replay: Vec<TokenStream>,
    /// Model requirements of every payload, attached to the declaration's impl and error.
    pub(super) predicates: Vec<WherePredicate>,
}

impl ExternalSourceVariants {
    #[expect(
        clippy::too_many_lines,
        reason = "one quoted expansion, which reads as the code it generates"
    )]
    pub(super) fn push(
        &mut self,
        input: &DeriveInput,
        container: &Container<'_>,
        names: &ExternalNames<'_>,
        index: usize,
        variant: &Variant<'_>,
    ) -> syn::Result<()> {
        attribute_capability(&variant.original.attrs, &["rename"])?;
        let variant_name = &variant.ident;
        let failure_name = format_ident!("Payload{}", variant_name);
        let decoded = variant.attrs.name().deserialize_name();
        let emitted = variant.attrs.name().serialize_name();
        let error_path = names.error_path;
        let envelope = names.envelope;
        match variant.style {
            Style::Unit => {
                let parent_error = quote! { ::precision_wire_model::ObjectModelError<#error_path> };
                let project_unit = quote! {{
                    let bytes = ::precision_wire_model::checked_workspace_size(0, &[
                        ::std::mem::size_of::<(&::precision_wire_model::ModelOperation<'_, '_, '_, #parent_error>, &mut ::precision_wire_model::ModelVisitor<'_>)>(),
                        ::std::mem::size_of::<::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ScalarSourceError>>(),
                        ::std::mem::size_of::<::precision_wire_model::SourceNode<'_>>(),
                        ::std::mem::size_of::<::std::option::Option<::precision_wire_model::ScalarSourceError>>(),
                        ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::Projection>, ::precision_wire_model::ScalarSourceError>>(),
                        ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::Projection>, #parent_error>>(),
                        ::std::mem::size_of::<::std::option::Option<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::Projection>, #parent_error>>>(),
                        ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::std::ops::ControlFlow<(), ::precision_wire_model::Projection>>, #parent_error>>(),
                    ])?;
                    let projected = context.with_local_scratch(bytes, || operation.with_child(
                        |source| ::precision_wire_model::ObjectModelError::Declaration { source: #error_path::UnitText(source) },
                        |child| <::std::string::String as ::precision_wire_model::SourceModel>::with_source(
                            child,
                            ::precision_wire_model::SourceNode::Text(::precision_wire_model::WireText::Utf8(#emitted)),
                            visitor,
                        ).map(::std::ops::ControlFlow::Continue),
                    ), ::precision_wire_model::ObjectModelError::from)?;
                    ::std::result::Result::Ok(projected.continue_value()
                        .and_then(::std::ops::ControlFlow::continue_value)
                        .unwrap_or(::precision_wire_model::Projection::Stopped))
                }};
                self.text.push(quote! {
                    let matched = match label.try_equals_in(#decoded, context)? {
                        ::std::ops::ControlFlow::Continue(matched) => matched,
                        ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped),
                    };
                    if matched {
                        return #project_unit;
                    }
                });
                self.members.push(quote! {
                    let matched = match label.try_equals_in(#decoded, context).map_err(#error_path::Projection)? {
                        ::std::ops::ControlFlow::Continue(matched) => matched,
                        ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                    };
                    if matched {
                        if !matches!(node, ::precision_wire_model::SourceNode::Null) {
                            return ::std::result::Result::Err(#error_path::UnitPayload {
                                variant: #decoded,
                                source: ::precision_wire_model::SourceShapeError::Mismatch {
                                    expected: ::precision_wire_model::SourceShape::Null, found: node.shape(),
                                },
                            });
                        }
                        selected = ::std::option::Option::Some(#index);
                        return ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()));
                    }
                });
                self.replay
                    .push(quote! { ::std::option::Option::Some(#index) => #project_unit, });
            }
            Style::Newtype | Style::Struct => {
                let (model, model_error) = self.payload_model(input, container, variant, names)?;
                self.classification.push(quote! {
                    #error_path::#failure_name { source } => source.classify(<#model as ::precision_wire_model::SourceModel>::classify_source_failure),
                });
                self.diagnostic_traversal.push(quote! {
                    #error_path::#failure_name { source } => source.visit_diagnostics(<#model as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
                });
                let validate_field =
                    SourceModelContract::validate_field(&model, &quote! { _occurrence });
                self.failures.push(quote! {
                    #[doc = concat!("Original ", #decoded, " payload conversion cause.")]
                    #[error("external variant payload conversion failed")]
                    #failure_name { #[doc = "Typed payload validation or projection failure."] #[source] source: ::precision_wire_model::ModelProjectionError<#model_error> },
                });
                self.text.push(quote! {
                    let matched = match label.try_equals_in(#decoded, context)? {
                        ::std::ops::ControlFlow::Continue(matched) => matched,
                        ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped),
                    };
                    if matched {
                        return ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #error_path::MissingPayload { variant: #decoded } });
                    }
                });
                self.members.push(quote! {
                    let matched = match label.try_equals_in(#decoded, context).map_err(#error_path::Projection)? {
                        ::std::ops::ControlFlow::Continue(matched) => matched,
                        ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                    };
                    if matched {
                        let outcome = #validate_field
                            .map_err(|source| #error_path::#failure_name { source })?;
                        if outcome == ::precision_wire_model::Projection::Stopped {
                            return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                        }
                        selected = ::std::option::Option::Some(#index);
                        retained = ::std::option::Option::Some(_occurrence);
                        return ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()));
                    }
                });
                self.replay.push(quote! {
                    ::std::option::Option::Some(#index) => {
                        let occurrence = retained.ok_or_else(|| ::precision_wire_model::ObjectModelError::Declaration { source: #error_path::MissingPayload { variant: #decoded } })?;
                        ::precision_wire_model::project_model_value::<#model, _>(context, &occurrence, &mut |value| {
                            let envelope = #envelope::builder().name(#emitted).value(value).build();
                            visitor(&envelope)
                        }).map_err(|source| ::precision_wire_model::ObjectModelError::Declaration { source: #error_path::#failure_name { source } })
                    },
                });
            }
            Style::Tuple => {
                return Err(syn::Error::new_spanned(
                    variant.original,
                    "tuple source variants require explicit capability coverage",
                ));
            }
        }
        Ok(())
    }

    /// The payload's model type, projected under the contract, and its error type.
    ///
    /// The model type is the payload as the impl's contract projects it; its error is that
    /// projection's own `SourceModel::Error`, so direct and buffered payloads share one shape.
    fn payload_model(
        &mut self,
        input: &DeriveInput,
        container: &Container<'_>,
        variant: &Variant<'_>,
        names: &ExternalNames<'_>,
    ) -> syn::Result<(TokenStream, TokenStream)> {
        let contract = names.contract;
        let name = &input.ident;
        let visibility = &input.vis;
        let variant_name = &variant.ident;
        if matches!(variant.style, Style::Newtype) {
            let [field] = variant.fields.as_slice() else {
                return Err(syn::Error::new_spanned(
                    variant.original,
                    "newtype source variant requires one field",
                ));
            };
            attribute_capability(&field.original.attrs, &[])?;
            refuse_borrowed_fields(&input.generics, &[field])?;
            let model = contract.field_model(source_field_type(field)?);
            self.predicates
                .push(parse_quote!(#model: ::precision_wire_model::SourceModel));
            let error = quote! { <#model as ::precision_wire_model::SourceModel>::Error };
            Ok((model, error))
        } else {
            let infix = match contract {
                SourceModelContract::Direct => "",
                SourceModelContract::Buffered => "Buffered",
            };
            let model_ident = format_ident!("__{}{}{}SourcePayload", name, infix, variant_name);
            let payload_error = format_ident!("{}{}Payload", names.error_name, variant_name);
            let mut declaration: DeriveInput =
                syn::parse_quote! { #visibility struct #model_ident; };
            declaration.generics = input.generics.clone();
            let projection = named_source(
                &declaration,
                container,
                &variant.fields,
                &payload_error,
                contract,
            )?;
            self.predicates
                .extend(declaration_predicates(&variant.fields, contract)?);
            let item =
                source_parameters::payload_item(&declaration.vis, &model_ident, &input.generics);
            self.declarations.push(quote! { #item #projection });
            let arguments = source_parameters::arguments(&input.generics);
            let payload = if arguments.is_empty() {
                quote! { #model_ident }
            } else {
                quote! { #model_ident<#(#arguments),*> }
            };
            // The payload's own error has no lifetime: a buffered payload wraps it as Buffered does.
            let payload_error_path = source_parameters::error_path(&payload_error, &input.generics);
            let object_error =
                quote! { ::precision_wire_model::ObjectModelError<#payload_error_path> };
            let error = match contract {
                SourceModelContract::Direct => object_error,
                SourceModelContract::Buffered => {
                    quote! { ::precision_wire_model::BufferedModelError<#object_error> }
                }
            };
            Ok((contract.field_model(payload), error))
        }
    }
}
