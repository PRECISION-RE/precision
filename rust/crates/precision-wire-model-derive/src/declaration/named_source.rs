use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::{Container, Field};
use syn::{DeriveInput, Generics, Ident, parse_quote};

use super::named_source_fields::{FieldMode, NamedSourceFields};
use super::source_parameters;
use super::type_mentions::mentions;

pub(super) fn named_source(
    input: &DeriveInput,
    container: &Container<'_>,
    fields: &[Field<'_>],
    error_name: &Ident,
    contract: super::source_model_contract::SourceModelContract,
) -> syn::Result<TokenStream> {
    named_source_with_form(
        input,
        container,
        fields,
        error_name,
        contract,
        super::source_struct_form::SourceStructForm::MapOrSequence,
    )
}

pub(super) fn named_source_with_form(
    input: &DeriveInput,
    container: &Container<'_>,
    fields: &[Field<'_>],
    error_name: &Ident,
    contract: super::source_model_contract::SourceModelContract,
    form: super::source_struct_form::SourceStructForm,
) -> syn::Result<TokenStream> {
    named_source_with_contracts(
        input, container, fields, error_name, contract, contract, form,
    )
}

/// Uses the acquired shape of an internal payload and the declared contracts of its fields.
pub(super) fn named_internal_payload_source(
    input: &DeriveInput,
    container: &Container<'_>,
    fields: &[Field<'_>],
    error_name: &Ident,
    fields_contract: super::source_model_contract::SourceModelContract,
) -> syn::Result<TokenStream> {
    named_source_with_contracts(
        input,
        container,
        fields,
        error_name,
        super::source_model_contract::SourceModelContract::Buffered,
        fields_contract,
        super::source_struct_form::SourceStructForm::MapOrSequence,
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
fn named_source_with_contracts(
    input: &DeriveInput,
    container: &Container<'_>,
    fields: &[Field<'_>],
    error_name: &Ident,
    contract: super::source_model_contract::SourceModelContract,
    fields_contract: super::source_model_contract::SourceModelContract,
    form: super::source_struct_form::SourceStructForm,
) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let visibility = &input.vis;
    let view = contract.view(name);
    let validation_state = format_ident!("__{}ValidationState", view);
    let model_trait = contract.model_trait();
    let method = contract.method();
    let source_input = contract.input();
    let structure = contract.structure();
    let (entry, forwarding_method, validate_arg, validate_bytes, finish_preparation) =
        match contract {
            super::source_model_contract::SourceModelContract::Direct => (
                quote! { with_source_before_delivery },
                quote! {
                    fn #method(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: #source_input, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                        Self::with_source_before_delivery(operation, source, ::std::option::Option::None, visitor)
                    }
                },
                quote! { validate: ::std::option::Option<&mut dyn ::std::ops::FnMut() -> ::std::ops::ControlFlow<()>>, },
                quote! { ::std::mem::size_of::<::std::option::Option<&mut dyn ::std::ops::FnMut() -> ::std::ops::ControlFlow<()>>>(), },
                quote! {
                    let prepaid_delivery_bytes = if let ::std::option::Option::Some(validate) = validate {
                        const VALIDATION_BYTES: usize = ::std::mem::size_of::<&mut dyn ::std::ops::FnMut() -> ::std::ops::ControlFlow<()>>();
                        prepared.complete_retaining(VALIDATION_BYTES as u64)?;
                        if context.checkpoint()?.is_break() || validate().is_break() {
                            return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                        }
                        VALIDATION_BYTES
                    } else {
                        prepared.complete();
                        0
                    };
                },
            ),
            super::source_model_contract::SourceModelContract::Buffered => (
                quote! { #method },
                TokenStream::new(),
                TokenStream::new(),
                TokenStream::new(),
                quote! {
                    prepared.complete();
                    let prepaid_delivery_bytes = 0;
                },
            ),
        };
    for field in fields {
        super::source_field_type::source_field_rules(field)?;
    }
    let fields: Vec<_> = fields
        .iter()
        .filter(|field| !field.attrs.skip_deserializing())
        .collect();
    refuse_borrowed_fields(&input.generics, &fields)?;
    let count = fields.len();
    let arguments = source_parameters::arguments(&input.generics);
    let error_path = source_parameters::error_path(error_name, &input.generics);
    let mut generated = NamedSourceFields::default();
    for (index, field) in fields.iter().enumerate() {
        generated.push(
            field,
            index,
            count,
            &error_path,
            fields_contract,
            &FieldMode::View,
        )?;
    }
    let NamedSourceFields {
        variants,
        classification,
        diagnostic_traversal,
        names,
        validate_detached,
        positional,
        positional_missing,
        missing,
        emit,
        represented,
        predicates,
        ..
    } = generated;
    let unused = source_parameters::unused_parameters(&input.generics, &variants);
    let mut variants = variants;
    let phantom_classification = if unused.is_empty() {
        TokenStream::new()
    } else {
        quote! { #error_path::Parameter(never, _) => match *never {}, }
    };
    if !unused.is_empty() {
        variants.push(source_parameters::phantom_variant(&unused));
    }
    let unused_lifetimes = source_parameters::unused_lifetimes(&input.generics, &variants);
    let view_phantoms = [unused.clone(), unused_lifetimes].concat();
    let source_generics = source_parameters::source_bounds(&input.generics, predicates);
    let (source_implementation, source_arguments, source_conditions) =
        source_generics.split_for_impl();
    let mut view_generics = source_generics.clone();
    view_generics.params.insert(0, parse_quote!('source));
    let view_path = if arguments.is_empty() {
        quote! { #view }
    } else {
        quote! { #view::<'_, #(#arguments),*> }
    };
    let occurrence_bytes = quote! {
        // Each conversion consumes the previous result before returning its
        // own carrier. The occurrences and captured cause outlive the transfer.
        ::precision_wire_model::checked_workspace_size(
            ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, Self::Error>>()
                .max(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::Projection>, Self::Error>>())
                .max(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::std::ops::ControlFlow<(), ::precision_wire_model::Projection>>, Self::Error>>()) as u64,
            &[
                ::std::mem::size_of::<[::std::option::Option<::precision_wire_model::SourceOccurrence<'_>>; #count]>(),
                ::std::mem::size_of::<::std::option::Option<::precision_wire_model::TypedFailureCapture>>(),
                ::std::mem::size_of::<&::precision_wire_model::SourceContext<'_>>(),
                ::std::mem::size_of::<&mut ::precision_wire_model::ModelVisitor<'_>>(),
                ::std::mem::size_of::<&::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>>(),
            ],
        )
    };
    let preparation_bytes = quote! {
        ::precision_wire_model::checked_workspace_size(0, &[
            ::std::mem::size_of::<::precision_wire_model::SourceNode<'_>>(),
            #validate_bytes
        ])
    };
    let view_bytes = quote! {
        // The hook reference and the view's visitor reference use the same
        // admitted space, with the hook exhausted before the view is built.
        let delivery_visitor_bytes = ::std::mem::size_of::<&mut ::precision_wire_model::ModelVisitor<'_>>()
            .checked_sub(prepaid_delivery_bytes)
            .ok_or(::precision_wire_model::ProjectionError::WorkspaceSizeOverflow)?;
        ::precision_wire_model::checked_workspace_size(0, &[
            ::std::mem::size_of::<#view<'_, #(#arguments),*>>(),
            ::std::mem::size_of::<&::precision_wire_model::SourceContext<'_>>(),
            ::std::mem::size_of::<&::precision_wire_model::TypedFailureCapture>(),
            ::std::mem::size_of::<&[::std::option::Option<::precision_wire_model::SourceOccurrence<'_>>; #count]>(),
            delivery_visitor_bytes,
            ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, Self::Error>>(),
            ::std::mem::size_of::<::std::ops::ControlFlow<()>>(),
        ])
    };
    let workspace_failure = quote! {
        |source| match source {
            ::precision_wire_model::ProjectionError::Scratch(source) => ::precision_wire_model::ObjectModelError::Scratch(source),
            source => ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source)),
        }
    };
    let validation_residency = quote! {
        let occurrences = &mut *occurrences;
        let mut validation_failure = ::std::option::Option::None;
    };
    let sequence_arm = form.sequence_arm(&validation_state, &validation_residency);
    let sequence_method = form.sequence_method(
        &validation_state,
        &positional,
        &positional_missing,
        &missing,
        count,
        &error_path,
    );
    let sequence_position_field = match form {
        super::source_struct_form::SourceStructForm::MapOrSequence => quote! { position: usize, },
        super::source_struct_form::SourceStructForm::Object => TokenStream::new(),
    };
    let sequence_position_initial = match form {
        super::source_struct_form::SourceStructForm::MapOrSequence => quote! { position: 0, },
        super::source_struct_form::SourceStructForm::Object => TokenStream::new(),
    };
    let mismatch = form.mismatch();
    let error_declaration = super::named_source_error::named_source_error(
        name,
        visibility,
        error_name,
        &source_parameters::error_generics(&source_generics),
        &variants,
    );
    let unknown = if container.attrs.deny_unknown_fields() {
        quote! { ::std::result::Result::Err(#error_path::Unknown { decoded_bytes: member.utf8_len() }) }
    } else {
        quote! { ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) }
    };
    let unknown_detached = if container.attrs.deny_unknown_fields() {
        quote! { ::std::result::Result::Err(#error_path::Unknown { decoded_bytes }) }
    } else {
        quote! { ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) }
    };
    let validation = NamedViewValidation {
        names: &names,
        detached_fields: &validate_detached,
        sequence_arm: &sequence_arm,
        mismatch: &mismatch,
        unknown: &unknown,
        unknown_detached: &unknown_detached,
        missing: &missing,
        sequence_method: &sequence_method,
        sequence_position_field: &sequence_position_field,
        sequence_position_initial: &sequence_position_initial,
        validation_residency: &validation_residency,
    };
    let view_tokens = named_view(
        &view,
        &validation_state,
        &arguments,
        &view_generics,
        count,
        &error_path,
        &emit,
        &represented,
        &view_phantoms,
        &validation,
    );
    let classification_method = match contract {
        super::source_model_contract::SourceModelContract::Direct => {
            format_ident!("classify_source_failure")
        }
        super::source_model_contract::SourceModelContract::Buffered => {
            format_ident!("classify_buffered_failure")
        }
    };
    let traversal_method = match contract {
        super::source_model_contract::SourceModelContract::Direct => {
            format_ident!("visit_source_failure_diagnostics")
        }
        super::source_model_contract::SourceModelContract::Buffered => {
            format_ident!("visit_buffered_failure_diagnostics")
        }
    };
    // TODO: Admit generated reporter and validation failure handoffs under the original context.
    Ok(quote! {
        #error_declaration
        #view_tokens
        impl #source_implementation #model_trait for #name #source_arguments #source_conditions {
            type Error = ::precision_wire_model::ObjectModelError<#error_path>;
            fn #classification_method(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass {
                source.classify(|field| match field {
                    #error_path::Projection(_) => ::precision_wire_model::SourceFailureClass::Operational,
                    #error_path::Missing { .. } | #error_path::Duplicate { .. } | #error_path::Unknown { .. }
                    | #error_path::UnexpectedElement { .. } | #error_path::MissingElement { .. } => ::precision_wire_model::SourceFailureClass::SemanticRejection,
                    #(#classification)*
                    #phantom_classification
                })
            }
            fn #traversal_method(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                source.visit_diagnostics(|field, visitor| match field {
                    #error_path::Projection(_) | #error_path::Missing { .. } | #error_path::Duplicate { .. } | #error_path::Unknown { .. }
                    | #error_path::UnexpectedElement { .. } | #error_path::MissingElement { .. } => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
                    #(#diagnostic_traversal)*
                    #phantom_classification
                }, visitor)
            }
            #forwarding_method
            fn #entry(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: #source_input, #validate_arg visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                let context = operation.context();
                #structure
                let occurrence_bytes = #occurrence_bytes?;
                let preparation_bytes = #preparation_bytes?;
                let outcome = operation.with_prepared_local_construction(occurrence_bytes, preparation_bytes, |capture, prepared| {
                    let mut occurrences = [::std::option::Option::None; #count];
                    let validated = #view_path::validate(context, capture, &mut occurrences, &source)?;
                    if validated == ::precision_wire_model::Projection::Stopped {
                        return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                    }
                    if ::precision_wire_model::projection_checkpoint()?.is_break() {
                        return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                    }
                    #finish_preparation
                    if ::precision_wire_model::projection_checkpoint()?.is_break() {
                        return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                    }
                    let view_bytes = { #view_bytes }?;
                    context.with_local_scratch(view_bytes, || {
                        if context.checkpoint()?.is_break() {
                            return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
                        }
                        let view = #view_path::builder().context(*context).capture(capture).occurrences(&occurrences).build();
                        let outcome = visitor(&view);
                        if let ::std::option::Option::Some(source) = view.failure.into_inner() { return ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source }); }
                        ::std::result::Result::Ok(outcome.into())
                    }, #workspace_failure)
                }, #workspace_failure, || ::precision_wire_model::ObjectModelError::UnreportedTypedFailure)?;
                ::std::result::Result::Ok(match outcome {
                    ::std::ops::ControlFlow::Break(()) => ::precision_wire_model::Projection::Stopped,
                    ::std::ops::ControlFlow::Continue(projection) => projection,
                })
            }
        }
    })
}

/// A field whose type names a declared lifetime borrows the stored document, which the owned
/// source model cannot provide: a source value is only delivered for the duration of its callback.
pub(super) fn refuse_borrowed_fields(
    generics: &Generics,
    fields: &[&Field<'_>],
) -> syn::Result<()> {
    for field in fields {
        let ty = &field.original.ty;
        for lifetime in generics.lifetimes() {
            if mentions(quote! { #ty }, &lifetime.lifetime.ident) {
                return Err(syn::Error::new_spanned(
                    ty,
                    "borrowed source field requires a document borrow the owned source model does not provide",
                ));
            }
        }
    }
    Ok(())
}

struct NamedViewValidation<'tokens> {
    names: &'tokens [TokenStream],
    detached_fields: &'tokens [TokenStream],
    sequence_arm: &'tokens TokenStream,
    mismatch: &'tokens TokenStream,
    unknown: &'tokens TokenStream,
    unknown_detached: &'tokens TokenStream,
    missing: &'tokens [TokenStream],
    sequence_method: &'tokens TokenStream,
    sequence_position_field: &'tokens TokenStream,
    sequence_position_initial: &'tokens TokenStream,
    validation_residency: &'tokens TokenStream,
}

/// The borrowed view that delivers the validated members, with its object and value capabilities.
#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "the pieces of one expansion, each a token stream of its own"
)]
fn named_view(
    view: &Ident,
    validation_state: &Ident,
    arguments: &[TokenStream],
    view_generics: &Generics,
    count: usize,
    error_path: &TokenStream,
    emit: &[TokenStream],
    represented: &[TokenStream],
    unused: &[TokenStream],
    validation: &NamedViewValidation<'_>,
) -> TokenStream {
    let names = validation.names;
    let validate_detached = validation.detached_fields;
    let sequence_arm = validation.sequence_arm;
    let mismatch = validation.mismatch;
    let unknown = validation.unknown;
    let unknown_detached = validation.unknown_detached;
    let missing = validation.missing;
    let sequence_method = validation.sequence_method;
    let sequence_position_field = validation.sequence_position_field;
    let sequence_position_initial = validation.sequence_position_initial;
    let validation_residency = validation.validation_residency;
    let checkpoint = super::source_view_admission::source_validation_checkpoint();
    let (view_implementation, view_arguments, view_conditions) = view_generics.split_for_impl();
    let marker = if unused.is_empty() {
        TokenStream::new()
    } else {
        quote! {
            #[builder(skip = ::std::marker::PhantomData)]
            marker: ::std::marker::PhantomData<(#(#unused,)*)>,
        }
    };
    let view_derive = if arguments.is_empty() {
        quote! { #[derive(::std::fmt::Debug, ::bon::Builder)] }
    } else {
        quote! { #[derive(::bon::Builder)] }
    };
    let view_debug = if arguments.is_empty() {
        TokenStream::new()
    } else {
        quote! {
            impl #view_implementation ::std::fmt::Debug for #view #view_arguments #view_conditions {
                fn fmt(&self, formatter: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                    formatter.debug_struct(stringify!(#view)).finish_non_exhaustive()
                }
            }
        }
    };
    quote! {
        struct #validation_state<'state, 'source, Error: ::std::error::Error + 'static> {
            context: &'state ::precision_wire_model::SourceContext<'source>,
            occurrences: &'state mut [::std::option::Option<::precision_wire_model::SourceOccurrence<'source>>; #count],
            failure: &'state mut ::std::option::Option<::precision_wire_model::ObjectModelError<Error>>,
            #sequence_position_field
        }
        #view_derive
        struct #view #view_implementation #view_conditions {
            context: ::precision_wire_model::SourceContext<'source>,
            capture: &'source ::precision_wire_model::TypedFailureCapture,
            occurrences: &'source [::std::option::Option<::precision_wire_model::SourceOccurrence<'source>>; #count],
            #[builder(skip = [const { ::std::cell::Cell::new(::std::option::Option::None) }; #count])]
            membership: [::std::cell::Cell<::std::option::Option<bool>>; #count],
            #[builder(skip = ::std::cell::RefCell::new(::std::option::Option::None))]
            failure: ::std::cell::RefCell<::std::option::Option<#error_path>>,
            #marker
        }
        #view_debug
        impl #view_implementation #view #view_arguments #view_conditions {
            #sequence_method
            fn validate_member(
                state: &mut #validation_state<'_, 'source, #error_path>,
                member: ::precision_wire_model::WireText<'_>,
                occurrence: ::precision_wire_model::SourceOccurrence<'source>,
            ) -> ::std::result::Result<::std::ops::ControlFlow<()>, #error_path> {
                let names: &[&str] = &[#(#names),*];
                for (field, expected) in names.iter().enumerate() {
                    match member.try_equals_in(expected, state.context).map_err(#error_path::Projection)? {
                        ::std::ops::ControlFlow::Continue(true) => {
                            return Self::validate_detached_member(
                                state, ::precision_wire_model::DeclaredSourceMember::Known(field), occurrence,
                            );
                        }
                        ::std::ops::ControlFlow::Continue(false) => {}
                        ::std::ops::ControlFlow::Break(()) => {
                            return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                        }
                    }
                }
                #unknown
            }

            fn validate_detached_member(
                state: &mut #validation_state<'_, 'source, #error_path>,
                member: ::precision_wire_model::DeclaredSourceMember,
                occurrence: ::precision_wire_model::SourceOccurrence<'source>,
            ) -> ::std::result::Result<::std::ops::ControlFlow<()>, #error_path> {
                let index = match member {
                    ::precision_wire_model::DeclaredSourceMember::Known(index) => index,
                    ::precision_wire_model::DeclaredSourceMember::Unknown(decoded_bytes) => {
                        let _ = decoded_bytes;
                        return #unknown_detached;
                    }
                };
                let context = state.context;
                let occurrences = &mut *state.occurrences;
                let _ = (context, &*occurrences, occurrence);
                match index {
                    #(#validate_detached,)*
                    _ => unreachable!("field index originated from the declaration"),
                }
            }

            fn validation_failed(
                state: &mut #validation_state<'_, 'source, #error_path>,
                source: ::precision_wire_model::ObjectModelError<#error_path>,
            ) {
                *state.failure = ::std::option::Option::Some(source);
            }

            fn finish_member(
                state: &mut #validation_state<'_, 'source, #error_path>,
            ) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_path>> {
                let context = state.context;
                let occurrences = &mut *state.occurrences;
                let _ = (context, &*occurrences);
                #(#missing)*
                ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)
            }

            fn validate(
                context: &::precision_wire_model::SourceContext<'source>,
                capture: &::precision_wire_model::TypedFailureCapture,
                occurrences: &mut [::std::option::Option<::precision_wire_model::SourceOccurrence<'source>>; #count],
                source: &::precision_wire_model::SourceNode<'source>,
            ) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_path>> {
                #checkpoint
                // The separate typed failure destination stays live through
                // delivery. The local traversal result is moved out of its wrapper.
                let transfer = ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_path>>>()
                    .max(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::Projection>, ::precision_wire_model::ObjectModelError<#error_path>>>());
                let bytes = ::precision_wire_model::checked_workspace_size(transfer as u64, &[
                    ::std::mem::size_of::<#validation_state<'_, 'source, #error_path>>(),
                    ::std::mem::size_of::<::std::option::Option<::precision_wire_model::ObjectModelError<#error_path>>>(),
                    ::std::mem::size_of::<&::precision_wire_model::SourceNode<'source>>(),
                    ::std::mem::size_of::<&::precision_wire_model::SourceContext<'_>>(),
                    ::std::mem::size_of::<&::precision_wire_model::TypedFailureCapture>(),
                ])?;
                let outcome = context.with_local_scratch(bytes, || match *source {
                    ::precision_wire_model::SourceNode::Object(object) => {
                        #validation_residency
                        let mut validation_state = #validation_state { context, occurrences, failure: &mut validation_failure, #sequence_position_initial };
                        let outcome = if object.can_step_members() {
                            ::precision_wire_model::visit_declared_members(
                                context, capture, object, &mut validation_state, &[#(#names),*],
                                Self::validate_detached_member, Self::finish_member, Self::validation_failed,
                                #error_path::Projection,
                            )
                        } else {
                            ::precision_wire_model::IndexedMemberPreparation::visit_locally(
                                context, capture, object, validation_state, Self::validate_member, Self::finish_member, Self::validation_failed,
                                |source| ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source)),
                            )
                        };
                        if let ::std::option::Option::Some(source) = validation_failure { return ::std::result::Result::Err(source); }
                        let projected = outcome?;
                        #checkpoint
                        ::std::result::Result::Ok(projected)
                    }
                    #sequence_arm
                    _ => match capture.capture() {
                        ::std::result::Result::Ok(true) => ::std::result::Result::Err(#mismatch.into()),
                        ::std::result::Result::Ok(false) => ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped),
                        ::std::result::Result::Err(source) => ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Projection(source)),
                    },
                }, ::precision_wire_model::ObjectModelError::from)?;
                ::std::result::Result::Ok(match outcome {
                    ::std::ops::ControlFlow::Break(()) => ::precision_wire_model::Projection::Stopped,
                    ::std::ops::ControlFlow::Continue(projection) => projection,
                })
            }
        }
        impl #view_implementation ::precision_wire_model::WireValue for #view #view_arguments #view_conditions {
            fn visit_root(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> { visitor(::precision_wire_model::WireNode::Object(self)) }
        }
        impl #view_implementation ::precision_wire_model::WireObject for #view #view_arguments #view_conditions {
            fn visit_members(&self, visitor: &mut ::precision_wire_model::MemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                if self.failure.borrow().is_some() { return ::std::ops::ControlFlow::Break(()); }
                #(#emit)*
                ::std::ops::ControlFlow::Continue(())
            }
            fn visit_represented_members(&self, visitor: &mut ::precision_wire_model::RepresentedMemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                if self.failure.borrow().is_some() { return ::std::ops::ControlFlow::Break(()); }
                #(#represented)*
                ::std::ops::ControlFlow::Continue(())
            }
        }
    }
}
