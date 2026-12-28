use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::{Container, Style, Variant};
use serde_derive_internals::attr::TagType;
use syn::{DeriveInput, Ident, WherePredicate, parse_quote};

use super::attribute_capability::attribute_capability;
use super::named_source::{named_internal_payload_source, refuse_borrowed_fields};
use super::named_source_fields::declaration_predicates;
use super::source_model_contract::SourceModelContract;
use super::source_parameters;

/// The names an internal enum's generated code refers to.
pub(super) struct InternalNames<'a> {
    /// The declared error enum, named in declarations.
    pub(super) error: &'a Ident,
    /// The error enum with its declaration arguments, named in expressions.
    pub(super) error_path: &'a TokenStream,
    /// The envelope that carries the selected payload's tag and name.
    pub(super) envelope: &'a Ident,
    /// Field contract shared by the variant's projection and construction.
    pub(super) fields_contract: SourceModelContract,
}

#[derive(Default)]
pub(super) struct InternalSourceVariants {
    pub(super) has_unit: bool,
    pub(super) declarations: Vec<TokenStream>,
    pub(super) failures: Vec<TokenStream>,
    pub(super) classification: Vec<TokenStream>,
    pub(super) diagnostic_traversal: Vec<TokenStream>,
    pub(super) names: Vec<TokenStream>,
    pub(super) ordinals: Vec<TokenStream>,
    pub(super) payloads: Vec<TokenStream>,
    pub(super) objects: Vec<TokenStream>,
    /// Model requirements of every payload, attached to the declaration's impls and executor.
    pub(super) predicates: Vec<WherePredicate>,
}

impl InternalSourceVariants {
    pub(super) fn push(
        &mut self,
        container: &Container<'_>,
        names: &InternalNames<'_>,
        index: usize,
        variant: &Variant<'_>,
    ) -> syn::Result<()> {
        attribute_capability(&variant.original.attrs, &["rename", "skip_deserializing"])?;
        let TagType::Internal { tag } = container.attrs.tag() else {
            return Err(syn::Error::new_spanned(
                container.original,
                "expected an internal tag declaration",
            ));
        };
        let decoded = variant.attrs.name().deserialize_name();
        let emitted = variant.attrs.name().serialize_name();
        let ordinal = syn::LitInt::new(&index.to_string(), variant.ident.span());
        let identifier_error = format_ident!("{}Identifier", names.error);
        self.names.push(quote! {
            let matched = match label.try_equals_in(#decoded, context) {
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(matched)) => matched,
                ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::ops::ControlFlow::Break(()),
                ::std::result::Result::Err(source) => {
                    return select_failure(selection, capture, #identifier_error::Projection(source));
                }
            };
            if matched { selection.0 = ::std::option::Option::Some(::std::result::Result::Ok(#index)); return ::std::ops::ControlFlow::Continue(()); }
        });
        self.ordinals
            .push(quote! { #ordinal => ::std::result::Result::Ok(#index), });
        match variant.style {
            Style::Unit => {
                self.has_unit = true;
                self.push_unit(names, index, tag, emitted);
            }
            Style::Struct => self.push_named(container, names, index, variant)?,
            Style::Newtype => self.push_newtype(container, names, index, tag, variant)?,
            Style::Tuple => {
                return Err(syn::Error::new_spanned(
                    variant.original,
                    "internal source payload shape requires explicit capability coverage",
                ));
            }
        }
        Ok(())
    }

    fn push_unit(
        &mut self,
        names: &InternalNames<'_>,
        index: usize,
        tag_name: &str,
        emitted: &impl quote::ToTokens,
    ) {
        let error_path = names.error_path;
        let envelope = names.envelope;
        let empty = format_ident!("{}Empty", envelope);
        let resource = super::internal_source_admission::refusal(error_path);
        self.payloads.push(quote! {
            #index => {
                if let ::precision_wire_model::SourceNode::Sequence(sequence) = payload.node() {
                    state.nonempty = false;
                    state.unit_failure = ::std::option::Option::None;
                    let preparation = ::precision_wire_model::IndexedElementPreparation::new(context, capture);
                    let preparation = match preparation {
                        ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(preparation)) => preparation,
                        ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::ops::ControlFlow::Break(()),
                        ::std::result::Result::Err(source) => { Self::retain_failure(capture, state, #error_path::UnitTraversal(source)); return ::std::ops::ControlFlow::Break(()); }
                    };
                    let checked = preparation.visit(sequence, &mut *state, Self::unit_element, Self::unit_finish, Self::unit_failed);
                    if let ::std::option::Option::Some(source) = state.unit_failure.take() { Self::retain_failure(capture, state, #error_path::UnitTraversal(source)); return ::std::ops::ControlFlow::Break(()); }
                    if let ::std::result::Result::Err(source) = checked { Self::retain_failure(capture, state, #error_path::UnitTraversal(::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source)))); return ::std::ops::ControlFlow::Break(()); }
                    match ::precision_wire_model::projection_checkpoint() {
                        ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) => {},
                        ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::ops::ControlFlow::Break(()),
                        ::std::result::Result::Err(source) => { Self::retain_failure(capture, state, #error_path::UnitTraversal(::precision_wire_model::ObjectModelError::Projection(source))); return ::std::ops::ControlFlow::Break(()); }
                    }
                    if state.nonempty { Self::retain_failure(capture, state, #error_path::UnitElement); return ::std::ops::ControlFlow::Break(()); }
                }
                match #envelope::new(context, #tag_name, #emitted, &#empty).map_err(#resource) {
                    ::std::result::Result::Ok(envelope) => visitor(&envelope),
                    ::std::result::Result::Err(source) => { state.failure = ::std::option::Option::Some(source); ::std::ops::ControlFlow::Break(()) },
                }
            }
        });
    }

    fn push_named(
        &mut self,
        container: &Container<'_>,
        names: &InternalNames<'_>,
        index: usize,
        variant: &Variant<'_>,
    ) -> syn::Result<()> {
        let TagType::Internal { tag } = container.attrs.tag() else {
            return Err(syn::Error::new_spanned(
                container.original,
                "expected an internal tag declaration",
            ));
        };
        let error = names.error;
        let variant_name = &variant.ident;
        let generics = &container.original.generics;
        let model = format_ident!("__{}{}Payload", error, variant_name);
        let payload_error = format_ident!("{}{}PayloadError", error, variant_name);
        let visibility = &container.original.vis;
        let mut declaration: DeriveInput = syn::parse_quote! { #visibility struct #model; };
        declaration.generics = generics.clone();
        let projection = named_internal_payload_source(
            &declaration,
            container,
            &variant.fields,
            &payload_error,
            names.fields_contract,
        )?;
        self.predicates.extend(declaration_predicates(
            &variant.fields,
            names.fields_contract,
        )?);
        let item = source_parameters::payload_item(visibility, &model, generics);
        self.declarations.push(quote! { #[doc = "Buffered internal variant declaration capability."] #item #projection });
        let arguments = source_parameters::arguments(generics);
        let payload_type = if arguments.is_empty() {
            quote! { #model }
        } else {
            quote! { #model<#(#arguments),*> }
        };
        // The payload's own error has no lifetime: a buffered payload wraps its object error as Buffered does.
        let payload_error_path = source_parameters::error_path(&payload_error, generics);
        let model_error = quote! { ::precision_wire_model::BufferedModelError<::precision_wire_model::ObjectModelError<#payload_error_path>> };
        let payload = self.payload(
            names,
            &payload_type,
            &model_error,
            variant_name,
            tag,
            variant.attrs.name().serialize_name(),
        );
        self.payloads.push(quote! { #index => { #payload } });
        Ok(())
    }

    fn push_newtype(
        &mut self,
        container: &Container<'_>,
        names: &InternalNames<'_>,
        index: usize,
        tag: &str,
        variant: &Variant<'_>,
    ) -> syn::Result<()> {
        let [field] = variant.fields.as_slice() else {
            return Err(syn::Error::new_spanned(
                variant.original,
                "internal newtype requires one field",
            ));
        };
        attribute_capability(&field.original.attrs, &[])?;
        refuse_borrowed_fields(&container.original.generics, &[field])?;
        let model = field.ty;
        self.objects.push(quote! { #model });
        self.predicates.push(parse_quote!(::precision_wire_model::Buffered<#model>: ::precision_wire_model::SourceModel));
        let model_error = quote! { <::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::Error };
        let payload = self.payload(
            names,
            model,
            &model_error,
            &variant.ident,
            tag,
            variant.attrs.name().serialize_name(),
        );
        self.payloads.push(quote! { #index => { #payload } });
        Ok(())
    }

    fn payload(
        &mut self,
        names: &InternalNames<'_>,
        model: &impl quote::ToTokens,
        model_error: &TokenStream,
        variant_name: &Ident,
        tag: &str,
        emitted: &impl quote::ToTokens,
    ) -> TokenStream {
        let failure = format_ident!("Payload{}", variant_name);
        self.failures.push(quote! {
            #[doc = concat!("Original ", stringify!(#variant_name), " payload conversion failure.")]
            #[error("internal variant payload conversion failed")]
            #failure { #[doc = "Original buffered declared-field cause."] #[source] source: ::std::boxed::Box<::precision_wire_model::ModelProjectionError<#model_error>> },
        });
        let error_path = names.error_path;
        self.classification.push(quote! {
            #error_path::#failure { source } => source.classify(<::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::classify_source_failure),
        });
        self.diagnostic_traversal.push(quote! {
            #error_path::#failure { source } => source.visit_diagnostics(<::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
        });
        super::internal_source_payload::internal_source_payload(
            names.error_path,
            names.envelope,
            model,
            &failure,
            tag,
            emitted,
        )
    }
}
