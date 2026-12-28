use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::Field;
use syn::{Generics, Ident, Visibility, WherePredicate, parse_quote};

use super::named_source::refuse_borrowed_fields;
use super::named_source_fields::field_predicates;
use super::source_field_type::{source_field_rules, source_field_type};
use super::source_model_contract::SourceModelContract;
use super::source_parameters;

/// One tuple element: its error variant, its validation arm, its emission and its requirements.
struct Element {
    variant: TokenStream,
    classification: TokenStream,
    diagnostic_traversal: TokenStream,
    validate: TokenStream,
    emit: TokenStream,
    predicates: Vec<WherePredicate>,
}

/// The source projection of a tuple payload: a fixed-arity sequence validated element by element.
///
/// Returns the projection items and the model requirements of the element models.
#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn tuple_source(
    model: &Ident,
    error: &Ident,
    visibility: &Visibility,
    generics: &Generics,
    fields: &[Field<'_>],
    contract: SourceModelContract,
) -> syn::Result<(TokenStream, Vec<WherePredicate>)> {
    let refs: Vec<&Field<'_>> = fields.iter().collect();
    refuse_borrowed_fields(generics, &refs)?;
    let count = fields.len();
    let error_path = source_parameters::error_path(error, generics);
    let view = contract.view(model);
    let validation_state = format_ident!("__{}ValidationState", view);
    let mut variants = Vec::new();
    let mut classification = Vec::new();
    let mut diagnostic_traversal = Vec::new();
    let mut validate = Vec::new();
    let mut emit = Vec::new();
    let mut predicates = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let element = element(index, field, contract, &error_path)?;
        variants.push(element.variant);
        classification.push(element.classification);
        diagnostic_traversal.push(element.diagnostic_traversal);
        validate.push(element.validate);
        emit.push(element.emit);
        predicates.extend(element.predicates);
    }
    let unused = source_parameters::unused_parameters(generics, &variants);
    let phantom_classification = if unused.is_empty() {
        TokenStream::new()
    } else {
        quote! { #error_path::Parameter(never, _) => match *never {}, }
    };
    if !unused.is_empty() {
        variants.push(source_parameters::phantom_variant(&unused));
    }
    let source_generics = source_parameters::source_bounds(generics, predicates.clone());
    let (source_implementation, source_arguments, source_conditions) =
        source_generics.split_for_impl();
    let error_generics = source_parameters::error_generics(&source_generics);
    let (error_implementation, _, error_conditions) = error_generics.split_for_impl();
    let mut view_generics = source_generics.clone();
    view_generics.params.insert(0, parse_quote!('source));
    let arguments = source_parameters::arguments(generics);
    let view_path = if generics.params.is_empty() {
        quote! { #view }
    } else {
        quote! { #view::<'_, #(#arguments),*> }
    };
    let admission = super::source_view_admission::source_view_admission(
        &quote! { #view<'_, #(#arguments),*> },
        &error_path,
        &quote! { 0 },
    );
    let validation_bytes = quote! {
            ::std::mem::size_of::<::std::option::Option<::precision_wire_model::ObjectModelError<#error_path>>>()
                + ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ProjectionError>>()
                + ::std::mem::size_of::<&::precision_wire_model::SourceContext<'_>>()
                + ::std::mem::size_of::<&::precision_wire_model::TypedFailureCapture>()
                + ::std::mem::size_of::<&::precision_wire_model::SourceSequence<'_>>()
                + ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::IndexedElementPreparation<'_, '_, '_, #validation_state<'_, '_, #error_path>, #error_path>>, ::precision_wire_model::ObjectModelError<#error_path>>>()
                + ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::ScratchGrant<'_>>, ::precision_wire_model::ObjectModelError<#error_path>>>()
                + ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::ObjectModelError<#error_path>>>()
                + ::std::mem::size_of::<::std::result::Result<::precision_wire_model::ScratchGrant<'_>, ::precision_wire_model::ScratchRefusal>>()
                + ::std::mem::size_of::<::precision_wire_model::ScratchGrant<'_>>()
                + ::std::mem::size_of::<usize>()
                + ::std::mem::size_of::<usize>()
    };
    let checkpoint = super::source_view_admission::source_validation_checkpoint();
    let validation_result_admission =
        super::source_view_admission::validation_result_admission(&error_path);
    let (view_implementation, view_arguments, view_conditions) = view_generics.split_for_impl();
    let view_declaration = view_declaration(
        &view,
        &view_generics,
        count,
        &error_path,
        &source_parameters::markers(generics),
        &emit,
    );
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
    Ok((
        quote! {
            #[derive(::std::fmt::Debug, ::thiserror::Error)]
            #visibility enum #error #error_implementation #error_conditions {
                #[doc = "Tuple payload element count differs from the declared arity."]
                #[error("tuple source payload has {actual} elements, expected {expected}")]
                Length { #[doc = "Declared element count."] expected: usize, #[doc = "Observed element count."] actual: usize },
                #(#variants)*
            }
            struct #validation_state<'state, 'source, Error: ::std::error::Error + 'static> {
                context: &'state ::precision_wire_model::SourceContext<'source>,
                occurrences: &'state mut [::std::option::Option<::precision_wire_model::SourceOccurrence<'source>>; #count],
                failure: &'state mut ::std::option::Option<::precision_wire_model::ObjectModelError<Error>>,
                position: usize,
            }
            #view_declaration
            impl #view_implementation #view #view_arguments #view_conditions {
                fn validate_element(
                    state: &mut #validation_state<'_, 'source, #error_path>,
                    occurrence: ::precision_wire_model::SourceOccurrence<'source>,
                ) -> ::std::result::Result<::std::ops::ControlFlow<()>, #error_path> {
                    let context = state.context;
                    let occurrences = &mut *state.occurrences;
                    match state.position {
                        #(#validate)*
                        index => return ::std::result::Result::Err(#error_path::Length { expected: #count, actual: index + 1 }),
                    }
                    state.position += 1;
                    ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()))
                }

                fn validation_failed(
                    state: &mut #validation_state<'_, 'source, #error_path>,
                    source: ::precision_wire_model::ObjectModelError<#error_path>,
                ) {
                    *state.failure = ::std::option::Option::Some(source);
                }

                fn finish_element(
                    state: &mut #validation_state<'_, 'source, #error_path>,
                ) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_path>> {
                    if state.position != #count {
                        return ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #error_path::Length { expected: #count, actual: state.position } });
                    }
                    ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)
                }
            }
            impl #source_implementation #model_trait for #model #source_arguments #source_conditions {
                type Error = ::precision_wire_model::ObjectModelError<#error_path>;
                fn #classification_method(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass {
                    source.classify(|field| match field {
                        #error_path::Length { .. } => ::precision_wire_model::SourceFailureClass::SemanticRejection,
                        #(#classification)*
                        #phantom_classification
                    })
                }
                fn #traversal_method(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                    source.visit_diagnostics(|field, visitor| match field {
                        #error_path::Length { .. } => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
                        #(#diagnostic_traversal)*
                        #phantom_classification
                    }, visitor)
                }
                fn #method(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: #source_input, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                    let context = operation.context();
                    #structure
                    #admission
                    // TODO: Admit the operation, validation and returned-result handoff under the original context.
                    let projected = ::precision_wire_model::with_typed_failure_scope(|capture| {
                    let _view_grant = &view_grant;
                    let mut view = #view_path { context: *context, capture, occurrences: [::std::option::Option::None; #count], failure: ::std::cell::RefCell::new(::std::option::Option::None), marker: ::std::marker::PhantomData };
                    #validation_result_admission
                    #checkpoint
                    let validation_memory = context.reserve(1, (#validation_bytes) as u64);
                    #checkpoint
                    let validation_memory = validation_memory?;
                    let mut validation_failure = ::std::option::Option::None;
                    match source {
                        ::precision_wire_model::SourceNode::Sequence(sequence) => {
                            let ::std::ops::ControlFlow::Continue(preparation) = ::precision_wire_model::IndexedElementPreparation::new(context, capture)? else {
                                return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
                            };
                            let validation_state = #validation_state { context, occurrences: &mut view.occurrences, failure: &mut validation_failure, position: 0 };
                            let outcome = preparation.visit(sequence, validation_state, #view_path::validate_element, #view_path::finish_element, #view_path::validation_failed);
                            if let ::std::option::Option::Some(source) = validation_failure { return ::std::result::Result::Err(source); }
                            let outcome = outcome.map_err(|source| ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source)))?;
                            #checkpoint
                            if outcome == ::precision_wire_model::Projection::Stopped { return ::std::result::Result::Ok(outcome); }
                        }
                        _ => return match capture.capture() {
                            ::std::result::Result::Ok(true) => ::std::result::Result::Err(::precision_wire_model::SourceShapeError::Mismatch {
                                expected: ::precision_wire_model::SourceShape::Sequence, found: source.shape(),
                            }.into()),
                            ::std::result::Result::Ok(false) => ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped),
                            ::std::result::Result::Err(source) => ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Projection(source)),
                        },
                    }
                    drop(validation_failure);
                    drop(validation_memory);
                    #checkpoint
                    drop(validation_result_memory);
                    #checkpoint
                    let outcome = visitor(&view);
                    if let ::std::option::Option::Some(source) = view.failure.into_inner() { return ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source }); }
                    ::std::result::Result::Ok(outcome.into())
                    }).map_err(|error| match error {
                        ::precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
                        ::precision_wire_model::TypedFailureBoundaryError::Unreported => ::precision_wire_model::ObjectModelError::UnreportedTypedFailure,
                    });
                    let projected = match projected {
                        ::std::result::Result::Err(source) => operation.fail(source).map(|_| ::precision_wire_model::Projection::Stopped),
                        projected => projected,
                    };
                    drop(view_grant);
                    if projected.is_ok() && ::precision_wire_model::projection_checkpoint()?.is_break() { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); }
                    projected
                }
            }
        },
        predicates,
    ))
}

/// One tuple element under the contract: refused when its own projection refuses.
fn element(
    index: usize,
    field: &Field<'_>,
    contract: SourceModelContract,
    error_path: &TokenStream,
) -> syn::Result<Element> {
    source_field_rules(field)?;
    if field.attrs.skip_deserializing() {
        return Err(syn::Error::new_spanned(
            field.original,
            "tuple source element skip requires explicit capability coverage",
        ));
    }
    let ty = contract.field_model(source_field_type(field)?);
    let variant = format_ident!("Element{}", index);
    Ok(Element {
        variant: quote! {
            #[doc = concat!("Tuple element ", stringify!(#index), " conversion cause.")]
            #[error("tuple source element conversion failed")]
            #variant { #[source] source: ::std::boxed::Box<::precision_wire_model::ModelProjectionError<<#ty as ::precision_wire_model::SourceModel>::Error>> },
        },
        classification: quote! {
            #error_path::#variant { source } => source.classify(<#ty as ::precision_wire_model::SourceModel>::classify_source_failure),
        },
        diagnostic_traversal: quote! {
            #error_path::#variant { source } => source.visit_diagnostics(<#ty as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
        },
        validate: quote! {
            #index => {
                let outcome = ::precision_wire_model::project_model_value::<#ty, _>(context, &occurrence, &mut |_| ::std::ops::ControlFlow::Continue(()))
                    .map_err(|source| #error_path::#variant { source: ::std::boxed::Box::new(source) })?;
                if ::precision_wire_model::projection_checkpoint().map_err(|source| #error_path::#variant { source: ::std::boxed::Box::new(::precision_wire_model::ModelProjectionError::from(source)) })?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                if outcome == ::precision_wire_model::Projection::Stopped { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
                occurrences[#index] = ::std::option::Option::Some(occurrence);
            }
        },
        emit: quote! {
            if let ::std::option::Option::Some(occurrence) = self.occurrences[#index] {
                match ::precision_wire_model::project_model_value::<#ty, _>(&self.context, &occurrence, &mut |value| ::precision_wire_model::visit_child_in(&self.context, value, visitor)) {
                    ::std::result::Result::Ok(::precision_wire_model::Projection::Completed) => {},
                    ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped) => return ::std::ops::ControlFlow::Break(()),
                    ::std::result::Result::Err(source) => {
                        self.capture.retain_failure(&self.failure, || #error_path::#variant { source: ::std::boxed::Box::new(source) }, |source| #error_path::#variant { source: ::std::boxed::Box::new(::precision_wire_model::ModelProjectionError::from(source)) });
                        return ::std::ops::ControlFlow::Break(());
                    }
                }
            }
        },
        predicates: field_predicates(field, &ty),
    })
}

/// The borrowed view that delivers the validated elements as a sequence.
fn view_declaration(
    view: &Ident,
    view_generics: &Generics,
    count: usize,
    error_path: &TokenStream,
    markers: &[TokenStream],
    emit: &[TokenStream],
) -> TokenStream {
    let (view_implementation, view_arguments, view_conditions) = view_generics.split_for_impl();
    quote! {
        #[doc = "Borrowed view of the validated tuple elements."]
        struct #view #view_implementation #view_conditions {
            context: ::precision_wire_model::SourceContext<'source>,
            capture: &'source ::precision_wire_model::TypedFailureCapture,
            occurrences: [::std::option::Option<::precision_wire_model::SourceOccurrence<'source>>; #count],
            failure: ::std::cell::RefCell<::std::option::Option<#error_path>>,
            marker: ::std::marker::PhantomData<(#(#markers,)*)>,
        }
        impl #view_implementation ::precision_wire_model::WireValue for #view #view_arguments #view_conditions {
            fn visit_root(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> { visitor(::precision_wire_model::WireNode::Sequence(self)) }
        }
        impl #view_implementation ::std::fmt::Debug for #view #view_arguments #view_conditions {
            fn fmt(&self, formatter: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                formatter.debug_struct(stringify!(#view)).finish_non_exhaustive()
            }
        }
        impl #view_implementation ::precision_wire_model::WireSequence for #view #view_arguments #view_conditions {
            fn visit_elements(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                if self.failure.borrow().is_some() { return ::std::ops::ControlFlow::Break(()); }
                #(#emit)*
                ::std::ops::ControlFlow::Continue(())
            }
        }
    }
}
