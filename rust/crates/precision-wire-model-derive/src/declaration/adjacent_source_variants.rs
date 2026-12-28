use super::named_source::refuse_borrowed_fields;
use super::named_source_fields::declaration_predicates;
use super::source_model_contract::SourceModelContract;
use super::source_parameters;
use super::source_struct_form::SourceStructForm;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::{Container, Style, Variant};
use syn::{DeriveInput, Ident, WherePredicate, parse_quote};

/// The names an adjacent enum's generated code refers to.
pub(super) struct AdjacentNames<'a> {
    /// The declared error enum, named in declarations.
    pub(super) error: &'a Ident,
    /// The error enum with its declaration arguments, named in expressions.
    pub(super) error_path: &'a TokenStream,
    /// The envelope that carries the selected payload's tag, content and name.
    pub(super) envelope: &'a Ident,
}

#[derive(Default)]
pub(super) struct AdjacentSourceVariants {
    pub(super) declarations: Vec<TokenStream>,
    pub(super) errors: Vec<TokenStream>,
    pub(super) classification: Vec<TokenStream>,
    pub(super) diagnostic_traversal: Vec<TokenStream>,
    pub(super) payloads: Vec<TokenStream>,
    pub(super) missing: Vec<TokenStream>,
    /// Model requirements of the direct and the buffered payload projections.
    pub(super) predicates: Vec<WherePredicate>,
}

impl AdjacentSourceVariants {
    pub(super) fn push(
        &mut self,
        container: &Container<'_>,
        names: &AdjacentNames<'_>,
        index: usize,
        variant: &Variant<'_>,
    ) -> syn::Result<()> {
        super::attribute_capability::attribute_capability(
            &variant.original.attrs,
            &["rename", "skip_deserializing"],
        )?;
        let ident = &variant.ident;
        let envelope = names.envelope;
        let error_path = names.error_path;
        let operation_name = format_ident!("{}Operation", envelope);
        let emitted = variant.attrs.name().serialize_name();
        let (model, direct_error, buffered_error) = self.model(container, names, index, variant)?;
        let (direct_failure, buffered_failure) =
            self.payload_failures(ident, index, &direct_error, &buffered_error);
        self.classification.push(quote! {
            #error_path::#direct_failure(source) => source.classify(<#model as ::precision_wire_model::SourceModel>::classify_source_failure),
            #error_path::#buffered_failure(source) => source.classify(<::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::classify_source_failure),
        });
        self.diagnostic_traversal.push(quote! {
            #error_path::#direct_failure(source) => source.visit_diagnostics(<#model as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
            #error_path::#buffered_failure(source) => source.visit_diagnostics(<::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
        });
        let value = if matches!(variant.style, Style::Unit) {
            quote! { ::std::option::Option::None }
        } else {
            quote! { ::std::option::Option::Some(value) }
        };
        self.payloads.push(quote! {
            #index => {
                let mut consume = |value: &dyn ::precision_wire_model::WireValue| {
                    let envelope = #envelope::builder().tag(tag).content(content).name(#emitted).maybe_value(#value).build();
                    visitor(&envelope)
                };
                match operation {
                    #operation_name::Direct => ::precision_wire_model::project_model_value::<#model, _>(context, &occurrence, &mut consume).map_err(#error_path::#direct_failure),
                    #operation_name::Inherited => ::precision_wire_model::project_model_value::<::precision_wire_model::Buffered<#model>, _>(context, &occurrence, &mut consume).map_err(#error_path::#buffered_failure),
                    #operation_name::Owned => {
                        let ::std::ops::ControlFlow::Continue(owned) = ::precision_wire_model::OwnedSource::new(context, &occurrence).map_err(#error_path::Projection)? else { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); };
                        ::precision_wire_model::project_model_value::<::precision_wire_model::Buffered<#model>, _>(context, &owned, &mut consume).map_err(#error_path::#buffered_failure)
                    },
                }
            }
        });
        let missing = match variant.style {
            Style::Unit => {
                quote! { let envelope = #envelope::builder().tag(tag).content(content).name(#emitted).build(); ::std::result::Result::Ok(visitor(&envelope).into()) }
            }
            Style::Newtype => quote! {
                let value = if buffered { <::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::missing_value() } else { <#model as ::precision_wire_model::SourceModel>::missing_value() };
                let value = value.ok_or(#error_path::MissingContent)?;
                let envelope = #envelope::builder().tag(tag).content(content).name(#emitted).value(value).build();
                ::std::result::Result::Ok(visitor(&envelope).into())
            },
            _ => quote! { ::std::result::Result::Err(#error_path::MissingContent) },
        };
        self.missing.push(quote! { #index => { #missing } });
        Ok(())
    }

    /// The direct and the acquired payload causes of one variant, named for the error enum's arms.
    pub(super) fn payload_failures(
        &mut self,
        ident: &Ident,
        index: usize,
        direct_error: &TokenStream,
        buffered_error: &TokenStream,
    ) -> (Ident, Ident) {
        let direct_failure = format_ident!("PayloadDirect{}", index);
        let buffered_failure = format_ident!("PayloadBuffered{}", index);
        self.errors.push(quote! {
            #[doc = concat!("Original direct ", stringify!(#ident), " payload cause.")]
            #[error("direct adjacent payload conversion failed")] #direct_failure(#[source] ::precision_wire_model::ModelProjectionError<#direct_error>),
            #[doc = concat!("Original acquired ", stringify!(#ident), " payload cause.")]
            #[error("acquired adjacent payload conversion failed")] #buffered_failure(#[source] ::precision_wire_model::ModelProjectionError<#buffered_error>),
        });
        (direct_failure, buffered_failure)
    }

    /// A tuple payload: its element sequence is validated under each contract, and the direct
    /// error is the payload's own error while the buffered error wraps it as Buffered does.
    fn tuple_model(
        &mut self,
        container: &Container<'_>,
        error: &Ident,
        index: usize,
        variant: &Variant<'_>,
    ) -> syn::Result<(TokenStream, TokenStream, TokenStream)> {
        let generics = &container.original.generics;
        let visibility = &container.original.vis;
        let model = format_ident!("__{}Payload{}", error, index);
        let direct = format_ident!("{}Payload{}TupleFields", error, index);
        let buffered = format_ident!("{}Payload{}BufferedTupleFields", error, index);
        let (direct_projection, direct_predicates) = super::tuple_source::tuple_source(
            &model,
            &direct,
            visibility,
            generics,
            &variant.fields,
            SourceModelContract::Direct,
        )?;
        let (buffered_projection, buffered_predicates) = super::tuple_source::tuple_source(
            &model,
            &buffered,
            visibility,
            generics,
            &variant.fields,
            SourceModelContract::Buffered,
        )?;
        self.predicates.extend(direct_predicates);
        self.predicates.extend(buffered_predicates);
        let item = source_parameters::payload_item(visibility, &model, generics);
        self.declarations
            .push(quote! { #item #direct_projection #buffered_projection });
        let arguments = source_parameters::arguments(generics);
        let model_type = if arguments.is_empty() {
            quote! { #model }
        } else {
            quote! { #model<#(#arguments),*> }
        };
        let direct_path = source_parameters::error_path(&direct, generics);
        let buffered_path = source_parameters::error_path(&buffered, generics);
        Ok((
            model_type,
            quote! { ::precision_wire_model::ObjectModelError<#direct_path> },
            quote! { ::precision_wire_model::BufferedModelError<::precision_wire_model::ObjectModelError<#buffered_path>> },
        ))
    }

    pub(super) fn model(
        &mut self,
        container: &Container<'_>,
        names: &AdjacentNames<'_>,
        index: usize,
        variant: &Variant<'_>,
    ) -> syn::Result<(TokenStream, TokenStream, TokenStream)> {
        let error = names.error;
        if matches!(variant.style, Style::Newtype) {
            let [field] = variant.fields.as_slice() else {
                return Err(syn::Error::new_spanned(
                    variant.original,
                    "adjacent newtype requires one declared field",
                ));
            };
            super::attribute_capability::attribute_capability(&field.original.attrs, &[])?;
            refuse_borrowed_fields(&container.original.generics, &[field])?;
            let model = super::source_field_type::source_field_type(field)?;
            self.predicates
                .push(parse_quote!(#model: ::precision_wire_model::SourceModel));
            self.predicates.push(parse_quote!(::precision_wire_model::Buffered<#model>: ::precision_wire_model::SourceModel));
            return Ok((
                model.clone(),
                quote! { <#model as ::precision_wire_model::SourceModel>::Error },
                quote! { <::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::Error },
            ));
        }
        if matches!(variant.style, Style::Unit) {
            let model = format_ident!("__{}Payload{}", error, index);
            self.declarations.push(quote! {
                    struct #model;
                    impl ::precision_wire_model::SourceModel for #model {
                        type Error = ::precision_wire_model::SourceShapeError;
                        fn classify_source_failure(_: &Self::Error) -> ::precision_wire_model::SourceFailureClass { ::precision_wire_model::SourceFailureClass::SemanticRejection }
                        fn visit_source_failure_diagnostics(_: &mut Self::Error, _: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) }
                        fn with_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::SourceNode<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> { <() as ::precision_wire_model::SourceModel>::with_source(operation, source, visitor) }
                    }
                    impl ::precision_wire_model::BufferedSourceModel for #model {
                        type Error = ::precision_wire_model::SourceShapeError;
                        fn classify_buffered_failure(_: &Self::Error) -> ::precision_wire_model::SourceFailureClass { ::precision_wire_model::SourceFailureClass::SemanticRejection }
                        fn visit_buffered_failure_diagnostics(_: &mut Self::Error, _: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) }
                        fn with_buffered_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::BufferedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> { <() as ::precision_wire_model::SourceModel>::with_source(operation, source.node(), visitor) }
                    }
                });
            return Ok((
                quote! { #model },
                quote! { ::precision_wire_model::SourceShapeError },
                quote! { <::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::Error },
            ));
        }
        if matches!(variant.style, Style::Tuple) {
            return self.tuple_model(container, error, index, variant);
        }
        let generics = &container.original.generics;
        let model = format_ident!("__{}Payload{}", error, index);
        let direct = format_ident!("{}Payload{}Fields", error, index);
        let buffered = format_ident!("{}Payload{}BufferedFields", error, index);
        let visibility = &container.original.vis;
        let mut declaration: DeriveInput = syn::parse_quote! { #visibility struct #model; };
        declaration.generics = generics.clone();
        let direct_projection = super::named_source::named_source_with_form(
            &declaration,
            container,
            &variant.fields,
            &direct,
            SourceModelContract::Direct,
            SourceStructForm::Object,
        )?;
        let buffered_projection = super::named_source::named_source_with_form(
            &declaration,
            container,
            &variant.fields,
            &buffered,
            SourceModelContract::Buffered,
            SourceStructForm::Object,
        )?;
        self.predicates.extend(declaration_predicates(
            &variant.fields,
            SourceModelContract::Direct,
        )?);
        self.predicates.extend(declaration_predicates(
            &variant.fields,
            SourceModelContract::Buffered,
        )?);
        let item = source_parameters::payload_item(visibility, &model, generics);
        self.declarations
            .push(quote! { #item #direct_projection #buffered_projection });
        let arguments = source_parameters::arguments(generics);
        let model_type = if arguments.is_empty() {
            quote! { #model }
        } else {
            quote! { #model<#(#arguments),*> }
        };
        // The payload's errors carry no lifetime, so a buffered payload wraps its object error.
        let direct_path = source_parameters::error_path(&direct, generics);
        let buffered_path = source_parameters::error_path(&buffered, generics);
        Ok((
            model_type,
            quote! { ::precision_wire_model::ObjectModelError<#direct_path> },
            quote! { ::precision_wire_model::BufferedModelError<::precision_wire_model::ObjectModelError<#buffered_path>> },
        ))
    }
}
