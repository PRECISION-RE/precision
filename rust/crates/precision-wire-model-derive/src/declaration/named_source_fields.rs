use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::Field;
use serde_derive_internals::attr::Default;
use syn::{Ident, WherePredicate, parse_quote};

use super::source_model_contract::SourceModelContract;

/// How an accepted member is retained: as its validated occurrence, or as its constructed value in a slot.
pub(super) enum FieldMode {
    /// The view replays the occurrence, which the member pass has validated.
    View,
    /// The constructed value is stored once, in the typed slot of the declaration's construction.
    Constructed {
        /// The typed slot of this field in the construction.
        slot: Ident,
    },
}

#[derive(Default)]
pub(super) struct NamedSourceFields {
    pub(super) variants: Vec<TokenStream>,
    pub(super) classification: Vec<TokenStream>,
    pub(super) diagnostic_traversal: Vec<TokenStream>,
    pub(super) validate: Vec<TokenStream>,
    pub(super) names: Vec<TokenStream>,
    pub(super) validate_detached: Vec<TokenStream>,
    pub(super) positional: Vec<TokenStream>,
    pub(super) positional_missing: Vec<TokenStream>,
    pub(super) missing: Vec<TokenStream>,
    pub(super) emit: Vec<TokenStream>,
    pub(super) represented: Vec<TokenStream>,
    /// Model requirements of the participating field models, attached to the declaration's impls.
    pub(super) predicates: Vec<WherePredicate>,
}

impl NamedSourceFields {
    #[expect(
        clippy::too_many_lines,
        reason = "one quoted expansion, which reads as the code it generates"
    )]
    pub(super) fn push(
        &mut self,
        field: &Field<'_>,
        index: usize,
        count: usize,
        error_name: &TokenStream,
        contract: SourceModelContract,
        mode: &FieldMode,
    ) -> syn::Result<()> {
        let ty = contract.field_model(super::source_field_type::source_field_type(field)?);
        self.predicates.extend(field_predicates(field, &ty));
        let validate_field = SourceModelContract::validate_field(&ty, &quote! { occurrence });
        let variant = format_ident!("Field{}", index);
        let (retained, accept) = retention(mode, index, &ty, &validate_field, &variant, error_name);
        let missing_value = if matches!(field.attrs.default(), Default::Default) {
            quote! { ::std::option::Option::Some(<#ty as ::precision_wire_model::SourceDefault>::default_value()) }
        } else {
            self.positional_missing.push(quote! {
                if position <= #index {
                    return ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #error_name::MissingElement { expected_fields: #count, actual_fields: position } });
                }
            });
            quote! { <#ty as ::precision_wire_model::SourceModel>::missing_value() }
        };
        let omit_field = field.attrs.skip_serializing_if().map_or_else(
            || quote! { let omit = false; },
            |predicate| {
                let absent_option = predicate.path.segments.last().is_some_and(|segment| segment.ident == "is_none");
                let predicate = if absent_option { quote! { ::precision_wire_model::FieldOmission::AbsentOption } } else { quote! { ::precision_wire_model::FieldOmission::EmptySequence } };
                quote! {
                    let omit = match ::precision_wire_model::omits_field_in(&self.context, value, #predicate) {
                        ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(omit)) => omit,
                        ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::ops::ControlFlow::Break(()),
                        ::std::result::Result::Err(source) => {
                            self.capture.retain_failure(&self.failure, || #error_name::#variant { source: ::std::boxed::Box::new(::precision_wire_model::ModelProjectionError::from(source)) }, #error_name::Projection);
                            return ::std::ops::ControlFlow::Break(());
                        }
                    };
                }
            },
        );
        let decoded_name = field.attrs.name().deserialize_name();
        let emitted_name = field.attrs.name().serialize_name();
        self.names.push(quote! { #decoded_name });
        self.variants.push(quote! {
            #[doc = concat!("Typed conversion of ", #decoded_name, ".")]
            #[error("declared source field conversion failed")]
            #variant { #[doc = "Original declared-field conversion cause."] #[source] source: ::std::boxed::Box<::precision_wire_model::ModelProjectionError<<#ty as ::precision_wire_model::SourceModel>::Error>> },
        });
        self.classification.push(quote! {
            #error_name::#variant { source } => source.classify(<#ty as ::precision_wire_model::SourceModel>::classify_source_failure),
        });
        self.diagnostic_traversal.push(quote! {
            #error_name::#variant { source } => source.visit_diagnostics(<#ty as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
        });
        self.validate.push(quote! {
            let matched = match member.try_equals_in(#decoded_name, context).map_err(#error_name::Projection)? {
                ::std::ops::ControlFlow::Continue(matched) => matched,
                ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
            };
            if matched {
                if #retained.is_some() { return ::std::result::Result::Err(#error_name::Duplicate { field: #decoded_name }); }
                #accept
                return ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()));
            }
        });
        self.validate_detached.push(quote! {
            #index => {
                if #retained.is_some() {
                    return ::std::result::Result::Err(#error_name::Duplicate { field: #decoded_name });
                }
                #accept
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()))
            }
        });
        self.positional.push(quote! {
            #index => {
                #accept
            }
        });
        let checkpoint = super::source_view_admission::source_validation_checkpoint();
        self.missing.push(quote! {
            if occurrences[#index].is_none() {
                #checkpoint
                let value = #missing_value;
                #checkpoint
                let value = value.ok_or_else(|| ::precision_wire_model::ObjectModelError::Declaration { source: #error_name::Missing { field: #decoded_name } })?;
                let outcome = ::precision_wire_model::try_project_in(context, value, &mut |_| {
                    ::std::result::Result::<_, ::std::convert::Infallible>::Ok(::std::ops::ControlFlow::Continue(()))
                });
                let outcome = outcome.map_err(|failure| match failure {
                    ::precision_wire_model::ProjectionVisitError::Projection { source } => ::precision_wire_model::ObjectModelError::Declaration { source: #error_name::#variant { source: ::std::boxed::Box::new(::precision_wire_model::ModelProjectionError::from(source)) } },
                    ::precision_wire_model::ProjectionVisitError::Visitor { source } => match source {},
                })?;
                #checkpoint
                if outcome == ::precision_wire_model::Projection::Stopped { return ::std::result::Result::Ok(outcome); }
            }
        });
        self.emit.push(quote! {
            if let ::std::option::Option::Some(occurrence) = self.occurrences[#index] {
                match ::precision_wire_model::project_model_value::<#ty, _>(&self.context, &occurrence, &mut |value| {
                    #omit_field
                    if omit { return ::std::ops::ControlFlow::Continue(()); }
                    ::precision_wire_model::visit_child_in(&self.context, value, &mut |node| visitor(::precision_wire_model::WireText::Utf8(#emitted_name), node))
                }) {
                    ::std::result::Result::Ok(::precision_wire_model::Projection::Completed) => {},
                    ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped) => return ::std::ops::ControlFlow::Break(()),
                    ::std::result::Result::Err(source) => {
                        self.capture.retain_failure(&self.failure, || #error_name::#variant { source: ::std::boxed::Box::new(source) }, #error_name::Projection);
                        return ::std::ops::ControlFlow::Break(());
                    }
                }
            } else {
                let ::std::option::Option::Some(value) = #missing_value else {
                    self.capture.retain_failure(&self.failure, || #error_name::Missing { field: #decoded_name }, #error_name::Projection);
                    return ::std::ops::ControlFlow::Break(());
                };
                #omit_field
                if !omit { ::precision_wire_model::visit_child_in(&self.context, value, &mut |node| visitor(::precision_wire_model::WireText::Utf8(#emitted_name), node))?; }
            }
        });
        let represented_omission = if field.attrs.skip_serializing_if().is_some() {
            quote! {
                let omit = if let ::std::option::Option::Some(omit) = self.membership[#index].get() {
                    omit
                } else {
                    let mut membership = ::std::option::Option::None;
                    let projected = ::precision_wire_model::project_model_value::<#ty, _>(&self.context, &occurrence, &mut |value| {
                        #omit_field
                        membership = ::std::option::Option::Some(omit);
                        ::std::ops::ControlFlow::Continue(())
                    });
                    match projected {
                        ::std::result::Result::Ok(::precision_wire_model::Projection::Completed) => {},
                        ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped) => return ::std::ops::ControlFlow::Break(()),
                        ::std::result::Result::Err(source) => {
                            self.capture.retain_failure(&self.failure, || #error_name::#variant { source: ::std::boxed::Box::new(source) }, #error_name::Projection);
                            return ::std::ops::ControlFlow::Break(());
                        }
                    }
                    let ::std::option::Option::Some(omit) = membership else { return ::std::ops::ControlFlow::Break(()); };
                    self.membership[#index].set(::std::option::Option::Some(omit));
                    omit
                };
            }
        } else {
            quote! { let omit = false; }
        };
        let missing_omission = if field.attrs.skip_serializing_if().is_some() {
            quote! {
                let omit = if let ::std::option::Option::Some(omit) = self.membership[#index].get() {
                    omit
                } else {
                    #omit_field
                    self.membership[#index].set(::std::option::Option::Some(omit));
                    omit
                };
            }
        } else {
            quote! { let omit = false; }
        };
        self.represented.push(quote! {
            if let ::std::option::Option::Some(occurrence) = self.occurrences[#index] {
                #represented_omission
                if !omit {
                    ::precision_wire_model::visit_represented_model_member::<#ty, _, _>(
                        &self.context, &occurrence, ::precision_wire_model::WireText::Utf8(#emitted_name),
                        self.capture, &self.failure,
                        |source| #error_name::#variant { source: ::std::boxed::Box::new(source) },
                        #error_name::Projection, visitor,
                    )?;
                }
            } else {
                let ::std::option::Option::Some(value) = #missing_value else {
                    self.capture.retain_failure(&self.failure, || #error_name::Missing { field: #decoded_name }, #error_name::Projection);
                    return ::std::ops::ControlFlow::Break(());
                };
                #missing_omission
                if !omit { visitor(::precision_wire_model::WireText::Utf8(#emitted_name), value)?; }
            }
        });
        Ok(())
    }
}

/// The model requirements one participating field adds to its declaration.
pub(super) fn field_predicates(field: &Field<'_>, model: &TokenStream) -> Vec<WherePredicate> {
    let mut predicates = vec![parse_quote!(#model: ::precision_wire_model::SourceModel)];
    if matches!(field.attrs.default(), Default::Default) {
        predicates.push(parse_quote!(#model: ::precision_wire_model::SourceDefault));
    }
    predicates
}

/// The model requirements of every participating field of a declared struct form.
pub(super) fn declaration_predicates(
    fields: &[Field<'_>],
    contract: SourceModelContract,
) -> syn::Result<Vec<WherePredicate>> {
    let mut predicates = Vec::new();
    for field in fields
        .iter()
        .filter(|field| !field.attrs.skip_deserializing())
    {
        let model = contract.field_model(super::source_field_type::source_field_type(field)?);
        predicates.extend(field_predicates(field, &model));
    }
    Ok(predicates)
}

/// The retained slot of one field and the statement that accepts a member into it, for the retention mode.
fn retention(
    mode: &FieldMode,
    index: usize,
    ty: &TokenStream,
    validate_field: &TokenStream,
    variant: &Ident,
    error_name: &TokenStream,
) -> (TokenStream, TokenStream) {
    match mode {
        FieldMode::View => (
            quote! { occurrences[#index] },
            quote! {
                let outcome = #validate_field;
                let outcome = outcome.map_err(|source| #error_name::#variant { source: ::std::boxed::Box::new(source) })?;
                if ::precision_wire_model::projection_checkpoint().map_err(#error_name::Projection)?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                if outcome == ::precision_wire_model::Projection::Stopped {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                occurrences[#index] = ::std::option::Option::Some(occurrence);
            },
        ),
        FieldMode::Constructed { slot } => (
            quote! { (*#slot) },
            quote! {
                let projected = ::precision_wire_model::construct_model_member_into::<#ty, _>(
                    operation, &occurrence, #slot,
                    |source| #error_name::#variant { source: ::std::boxed::Box::new(source) },
                )?;
                if ::precision_wire_model::projection_checkpoint().map_err(#error_name::Projection)?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                if projected == ::precision_wire_model::Projection::Stopped {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
            },
        ),
    }
}
