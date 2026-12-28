use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::{Container, Style, Variant};
use serde_derive_internals::attr::TagType;
use syn::{DeriveInput, Generics, Ident};

use super::internal_source_error::internal_source_error;
use super::internal_source_identifier::{decode_identifier, identifier_error};
use super::internal_source_variants::{InternalNames, InternalSourceVariants};
use super::named_constructed_source::{constructed_body, constructed_members};
use super::named_source_error::named_source_error;
use super::source_model_contract::SourceModelContract;

/// Typed construction of an internally tagged enum from its staged representation.
/// Optional borrowed projection shares the declaration with explicit owned construction.
#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn internal_constructed_source(
    input: &DeriveInput,
    container: &Container<'_>,
    variants: &[Variant<'_>],
    error: &Ident,
    contract: SourceModelContract,
    borrowed: bool,
) -> syn::Result<TokenStream> {
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "constructed source declarations are not covered for generic declarations",
        ));
    }
    let TagType::Internal { tag } = container.attrs.tag() else {
        return Err(syn::Error::new_spanned(
            input,
            "expected an internal tag declaration",
        ));
    };
    let name = &input.ident;
    let borrowed_projection = if borrowed {
        Some(super::internal_enum_source::internal_enum_source(
            input, container, variants, error, contract,
        )?)
    } else {
        None
    };
    let visibility = &input.vis;
    let tag_error = format_ident!("{}Identifier", error);
    let envelope = format_ident!("__{}Envelope", error);
    let error_path = quote! { #error };
    let internal_names = InternalNames {
        error,
        error_path: &error_path,
        envelope: &envelope,
        fields_contract: contract,
    };
    let variants: Vec<&Variant<'_>> = variants
        .iter()
        .filter(|variant| !variant.attrs.skip_deserializing())
        .collect();
    let count = variants.len();
    // The tag names, ordinals and payload failures are the shared ones of the internal declaration.
    let mut generated = InternalSourceVariants::default();
    for (index, variant) in variants.iter().enumerate() {
        generated.push(container, &internal_names, index, variant)?;
    }
    let InternalSourceVariants {
        failures,
        names,
        ordinals,
        ..
    } = generated;
    let mut arms = Vec::with_capacity(count);
    let mut declarations = Vec::new();
    let mut classification = Vec::new();
    let mut diagnostic_traversal = Vec::new();
    for (index, variant) in variants.iter().enumerate() {
        match variant.style {
            Style::Unit => arms.push(unit_arm(name, error, index, &variant.ident)),
            Style::Struct => {
                let (arm, variant_declarations, variant_classification, variant_traversal) =
                    named_arm(input, container, error, index, variant, contract, borrowed)?;
                arms.push(arm);
                declarations.extend(variant_declarations);
                classification.push(variant_classification);
                diagnostic_traversal.push(variant_traversal);
            }
            Style::Newtype => {
                let [field] = variant.fields.as_slice() else {
                    return Err(syn::Error::new_spanned(
                        variant.original,
                        "internal newtype requires one field",
                    ));
                };
                let model = field.ty;
                let failure = format_ident!("Payload{}", variant.ident);
                classification.push(quote! {
                    #error::#failure { source } => source.classify(<::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::classify_source_failure),
                });
                diagnostic_traversal.push(quote! {
                    #error::#failure { source } => source.visit_diagnostics(<::precision_wire_model::Buffered<#model> as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
                });
                arms.push(newtype_arm(name, error, index, variant)?);
            }
            Style::Tuple => {
                return Err(syn::Error::new_spanned(
                    variant.original,
                    "constructed internal enum covers unit, named and newtype variants only",
                ));
            }
        }
    }
    let identifier = decode_identifier(&tag_error, &names, &ordinals, count, contract);
    let executor = format_ident!("__{}ConstructedExecutor", error);
    let source_input = match contract {
        SourceModelContract::Direct => quote! { ::precision_wire_model::StagedSource<'_> },
        SourceModelContract::Buffered => quote! { ::precision_wire_model::BufferedSource<'_> },
    };
    let acquire = match contract {
        SourceModelContract::Direct => {
            quote! { ::precision_wire_model::acquire_tagged_source_with_state_in(context, capture, source.node(), #tag, (context, capture, &mut tag_failure), Self::decode_retaining, (construction_context, &mut constructed, &mut failure), Self::consume) }
        }
        SourceModelContract::Buffered => {
            quote! { ::precision_wire_model::with_buffered_tagged_source_with_state_in(context, capture, source, #tag, (context, capture, &mut tag_failure), Self::decode_retaining, (construction_context, &mut constructed, &mut failure), Self::consume) }
        }
    };
    let error_declaration = internal_source_error(
        error,
        &tag_error,
        visibility,
        &Generics::default(),
        &failures,
    );
    let identifier_declaration = identifier_error(&tag_error, visibility);
    let projection = borrowed_projection
        .unwrap_or_else(|| quote! { #identifier_declaration #error_declaration });
    let has_unit = variants
        .iter()
        .any(|variant| matches!(variant.style, Style::Unit));
    let helper = constructed_executor(
        name,
        error,
        &tag_error,
        &executor,
        &source_input,
        &identifier,
        &arms,
        count,
        &acquire,
        has_unit,
    );
    let classify = super::internal_enum_source::classify_failure(
        &error_path,
        &tag_error,
        &classification,
        &TokenStream::new(),
    );
    let traverse = super::internal_enum_source::visit_failure_diagnostics(
        &error_path,
        &tag_error,
        &diagnostic_traversal,
        &TokenStream::new(),
    );
    let implementations = construction_impls(
        name, error, &executor, contract, borrowed, &classify, &traverse,
    );
    Ok(quote! {
        #projection
        #(#declarations)*
        #helper
        #implementations
    })
}

#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
#[expect(
    clippy::too_many_arguments,
    reason = "the pieces of one expansion, each a token stream of its own"
)]
fn constructed_executor(
    name: &Ident,
    error: &Ident,
    identifier_error: &Ident,
    executor: &Ident,
    source_input: &TokenStream,
    identifier: &TokenStream,
    arms: &[TokenStream],
    count: usize,
    acquire: &TokenStream,
    has_unit: bool,
) -> TokenStream {
    let unit_state = format_ident!("{}UnitState", executor);
    let unit_declaration = has_unit.then(|| quote! {
        struct #unit_state<'state> {
            nonempty: &'state mut bool,
            failure: &'state mut ::std::option::Option<::precision_wire_model::ObjectModelError<::std::convert::Infallible>>,
        }
    });
    let unit_helpers = has_unit.then(|| quote! {
            fn unit_element(state: &mut #unit_state<'_>, _: ::precision_wire_model::SourceOccurrence<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::std::convert::Infallible> {
                *state.nonempty = true;
                ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()))
            }
            fn unit_finish(_: &mut #unit_state<'_>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<::std::convert::Infallible>> {
                ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)
            }
            fn unit_failed(state: &mut #unit_state<'_>, source: ::precision_wire_model::ObjectModelError<::std::convert::Infallible>) {
                *state.failure = ::std::option::Option::Some(source);
            }
            fn unit_payload(context: &::precision_wire_model::SourceContext<'_>, capture: &::precision_wire_model::TypedFailureCapture, payload: ::precision_wire_model::BufferedSource<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), bool>, ::precision_wire_model::ObjectModelError<::std::convert::Infallible>> {
                let ::precision_wire_model::SourceNode::Sequence(sequence) = payload.node() else { return ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(true)); };
                let ::std::ops::ControlFlow::Continue(preparation) = ::precision_wire_model::IndexedElementPreparation::new(context, capture)? else { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); };
                let mut nonempty = false;
                let mut failure = ::std::option::Option::None;
                let state = #unit_state { nonempty: &mut nonempty, failure: &mut failure };
                let outcome = preparation.visit(sequence, state, Self::unit_element, Self::unit_finish, Self::unit_failed);
                if let ::std::option::Option::Some(source) = failure { return ::std::result::Result::Err(source); }
                let outcome = outcome.map_err(::precision_wire_model::ObjectModelError::Projection)?;
                if ::precision_wire_model::projection_checkpoint()?.is_break() { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
                if outcome == ::precision_wire_model::Projection::Stopped && !nonempty { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(!nonempty))
            }
    });
    let unit_bytes = has_unit.then(|| quote! {
        .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::precision_wire_model::IndexedElementPreparation<'_, '_, '_, #unit_state<'_>, ::std::convert::Infallible>>, ::precision_wire_model::ObjectModelError<::std::convert::Infallible>>>())
        .saturating_add(::std::mem::size_of::<::std::option::Option<::precision_wire_model::ObjectModelError<::std::convert::Infallible>>>())
    });
    quote! {
        struct #executor;
        #unit_declaration
        impl #executor {
            #identifier
            #unit_helpers

            fn select_failure(capture: &::precision_wire_model::TypedFailureCapture, source: #error) -> ::std::result::Result<::std::ops::ControlFlow<(), #name>, #error> {
                if capture.owns_stop() { return ::std::result::Result::Err(source); }
                match capture.capture() {
                    ::std::result::Result::Ok(true) => ::std::result::Result::Err(source),
                    ::std::result::Result::Ok(false) => ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                    ::std::result::Result::Err(source) => ::std::result::Result::Err(#error::Projection(source)),
                }
            }

            fn consume<'payload>(capture: &::precision_wire_model::TypedFailureCapture, arguments: &mut (::precision_wire_model::ConstructionContext<'_, '_, '_>, &mut ::std::option::Option<#name>, &mut ::std::option::Option<#error>), index: &usize, payload: ::precision_wire_model::BufferedSource<'payload>) -> ::std::ops::ControlFlow<()> {
                let (construction_context, constructed, failure) = arguments;
                let construction_context = *construction_context;
                let context = construction_context.context();
                let _ = context;
                let constructed = &mut **constructed;
                let failure = &mut **failure;
                let outcome = match *index {
                    #(#arms)*
                    index => { *failure = ::std::option::Option::Some(#error::SelectedOrdinal { index, variants: #count }); ::std::ops::ControlFlow::Break(()) }
                };
                if let ::std::option::Option::Some(source) = failure.take() {
                    *failure = if capture.owns_stop() { ::std::option::Option::Some(source) } else { match capture.capture() {
                        ::std::result::Result::Ok(true) => ::std::option::Option::Some(source),
                        ::std::result::Result::Ok(false) => ::std::option::Option::None,
                        ::std::result::Result::Err(source) => ::std::option::Option::Some(#error::Projection(source)),
                    }};
                }
                outcome
            }

            fn construct(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, #error>, source: #source_input) -> ::std::result::Result<::std::ops::ControlFlow<(), #name>, #error> {
                let construction_context = operation.construction_context();
                if ::precision_wire_model::projection_checkpoint().map_err(#error::Projection)?.is_break() { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
                let acquisition = ::std::mem::size_of::<::std::option::Option<#name>>()
                    .saturating_add(::std::mem::size_of::<::std::option::Option<#error>>())
                    .saturating_add(::std::mem::size_of::<::std::option::Option<::precision_wire_model::TypedFailureCapture>>())
                    .saturating_add(::std::mem::size_of::<(::precision_wire_model::ConstructionContext<'_, '_, '_>, #source_input)>())
                    .saturating_add(::std::mem::size_of::<(::precision_wire_model::ConstructionContext<'_, '_, '_>, #source_input)>())
                    .saturating_add(::std::mem::size_of::<fn(&::precision_wire_model::TypedFailureCapture, (::precision_wire_model::ConstructionContext<'_, '_, '_>, #source_input)) -> ::std::result::Result<::std::ops::ControlFlow<(), #name>, #error>>())
                    .saturating_add(::std::mem::size_of::<(::precision_wire_model::ConstructionContext<'_, '_, '_>, &mut ::std::option::Option<#name>, &mut ::std::option::Option<#error>)>())
                    .saturating_add(::std::mem::size_of::<(::precision_wire_model::ConstructionContext<'_, '_, '_>, &mut ::std::option::Option<#name>, &mut ::std::option::Option<#error>)>())
                    .saturating_add(::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture)>())
                    .saturating_add(::std::mem::size_of::<::std::option::Option<#identifier_error>>())
                    .saturating_add(::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture, &mut ::std::option::Option<#identifier_error>)>())
                    .saturating_add(::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture, &mut ::std::option::Option<#identifier_error>)>())
                    .saturating_add(::std::mem::size_of::<fn(&mut (&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture, &mut ::std::option::Option<#identifier_error>), &dyn ::precision_wire_model::SourceValue) -> ::std::result::Result<::std::ops::ControlFlow<(), usize>, #identifier_error>>())
                    .saturating_add(::std::mem::size_of::<fn(&mut (&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture), &dyn ::precision_wire_model::SourceValue) -> ::std::result::Result<::std::ops::ControlFlow<(), usize>, #identifier_error>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<(u64, u64), ::precision_wire_model::ProjectionError>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), usize>, #identifier_error>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), usize>, #identifier_error>>())
                    .saturating_add(::std::mem::size_of::<for<'payload> fn(&::precision_wire_model::TypedFailureCapture, &mut (::precision_wire_model::ConstructionContext<'_, '_, '_>, &mut ::std::option::Option<#name>, &mut ::std::option::Option<#error>), &usize, ::precision_wire_model::BufferedSource<'payload>) -> ::std::ops::ControlFlow<()>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::TaggedSourceError<#identifier_error>>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), #name>, #error>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::ProjectionError>>())
                    .saturating_add(::std::mem::size_of::<usize>())
                    #unit_bytes;
                // The scoped acquisition has returned before its typed result
                // crosses the enclosing construction boundary.
                let delivery = ::std::mem::size_of::<::std::option::Option<::precision_wire_model::TypedFailureCapture>>()
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), #name>, #error>>())
                    .saturating_add(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::std::ops::ControlFlow<(), #name>>, #error>>());
                let bytes = acquisition.max(delivery);
                let bytes = u64::try_from(bytes).map_err(|_| #error::Projection(::precision_wire_model::ProjectionError::WorkspaceSizeOverflow))?;
                operation.with_local_construction(bytes, move |capture| {
                    Self::construct_captured(capture, (construction_context, source))
                }, #error::Projection, || #error::UnreportedTypedFailure)
            }

            fn construct_captured(capture: &::precision_wire_model::TypedFailureCapture, (construction_context, source): (::precision_wire_model::ConstructionContext<'_, '_, '_>, #source_input)) -> ::std::result::Result<::std::ops::ControlFlow<(), #name>, #error> {
                let context = construction_context.context();
                let mut constructed = ::std::option::Option::None;
                let mut failure = ::std::option::Option::None;
                let mut tag_failure = ::std::option::Option::None;
                let projected = #acquire;
                let outcome = if let ::std::option::Option::Some(source) = tag_failure.take() {
                    ::std::result::Result::Err(#error::Tag(::precision_wire_model::TaggedSourceError::Tag { source }))
                } else if let ::std::option::Option::Some(source) = failure.take() {
                    let selected = Self::select_failure(capture, source);
                    drop(projected);
                    #[allow(clippy::drop_non_drop, reason = "a generated type may own a destructor or none")]
                    drop(constructed);
                    selected
                } else { match projected {
                    ::std::result::Result::Err(source) => {
                        let source = #error::Tag(source);
                        let selected = Self::select_failure(capture, source);
                        #[allow(clippy::drop_non_drop, reason = "a generated type may own a destructor or none")]
                        drop(constructed);
                        selected
                    },
                    ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped) => {
                        #[allow(clippy::drop_non_drop, reason = "a generated type may own a destructor or none")]
                        drop(constructed);
                        ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()))
                    },
                    ::std::result::Result::Ok(::precision_wire_model::Projection::Completed) => constructed.map(::std::ops::ControlFlow::Continue).ok_or(#error::Projection(::precision_wire_model::ProjectionError::ZeroRoot)),
                }};
                let outcome = match outcome {
                    ::std::result::Result::Err(source) if capture.owns_stop() => ::std::result::Result::Err(source),
                    ::std::result::Result::Err(source) => Self::select_failure(capture, source),
                    success => success,
                };
                outcome
            }
        }
    }
}

/// The construction and projection impls of the enum, over its consume arms.
fn construction_impls(
    name: &Ident,
    error: &Ident,
    executor: &Ident,
    contract: SourceModelContract,
    borrowed: bool,
    classify: &TokenStream,
    traverse: &TokenStream,
) -> TokenStream {
    if matches!(contract, SourceModelContract::Buffered) {
        return buffered_impls(name, error, executor, borrowed, classify, traverse);
    }
    let projection = if borrowed {
        TokenStream::new()
    } else {
        quote! {
            impl ::precision_wire_model::SourceModel for #name {
                type Error = #error;
                fn classify_source_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { #classify }
                fn visit_source_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #traverse }
                const SOURCE_CONTRACT: ::precision_wire_model::SourceContract = ::precision_wire_model::SourceContract::Staged;
                fn with_source(_operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, _: ::precision_wire_model::SourceNode<'_>, _: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                    if ::precision_wire_model::projection_checkpoint().map_err(#error::Projection)?.is_break() {
                        return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
                    }
                    ::std::result::Result::Err(#error::Unprepared(::precision_wire_model::SourceStagingError::UnpreparedNode))
                }
                fn with_staged_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ModelProjectionError<Self::Error>>, source: ::precision_wire_model::StagedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ModelProjectionError<Self::Error>> {
                    let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::SourceConstruction>::construct_staged(operation, source)? else { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); };
                    ::std::result::Result::Ok(visitor(&value).into())
                }
            }
        }
    };
    quote! {
        #projection
        impl ::precision_wire_model::SourceConstruction for #name {
            type Value = Self;

            fn construct_direct(_operation: &::precision_wire_model::ModelOperation<'_, '_, '_, #error>, _: ::precision_wire_model::SourceNode<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, #error> {
                if ::precision_wire_model::projection_checkpoint().map_err(#error::Projection)?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                ::std::result::Result::Err(#error::Unprepared(::precision_wire_model::SourceStagingError::UnpreparedNode))
            }

            fn construct_staged(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ModelProjectionError<#error>>, source: ::precision_wire_model::StagedSource<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, ::precision_wire_model::ModelProjectionError<#error>> {
                // TODO: Admit deferred child mapping and returned-value custody under the original context.
                operation.with_child(|source| ::precision_wire_model::ModelProjectionError::Domain { source }, |child| #executor::construct(child, source))
            }
        }
    }
}

/// The consume arm of a unit variant: its payload must be empty.
/// The consume arm of a newtype variant: its inner value is constructed from the object without the tag member,
/// as serde delivers it, through the same payload failure the projected form reports.
fn newtype_arm(
    name: &Ident,
    error: &Ident,
    index: usize,
    variant: &Variant<'_>,
) -> syn::Result<TokenStream> {
    let [field] = variant.fields.as_slice() else {
        return Err(syn::Error::new_spanned(
            variant.original,
            "internal newtype requires one field",
        ));
    };
    let model = field.ty;
    let variant_name = &variant.ident;
    let failure = format_ident!("Payload{}", variant_name);
    Ok(quote! {
        #index => match <#model as ::precision_wire_model::BufferedSourceConstruction>::construct_buffered(&::precision_wire_model::ModelOperation::raw_construction(construction_context), payload) {
            ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(value)) => {
                *constructed = ::std::option::Option::Some(#name::#variant_name(value));
                ::std::ops::ControlFlow::Continue(())
            }
            ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => ::std::ops::ControlFlow::Break(()),
            ::std::result::Result::Err(source) => {
                *failure = ::std::option::Option::Some(#error::#failure {
                    source: ::std::boxed::Box::new(::precision_wire_model::ModelProjectionError::Domain {
                        source: ::precision_wire_model::BufferedModelError::Domain { source },
                    }),
                });
                ::std::ops::ControlFlow::Break(())
            }
        },
    })
}

fn unit_arm(name: &Ident, error: &Ident, index: usize, variant: &Ident) -> TokenStream {
    quote! {
        #index => {
            match Self::unit_payload(context, capture, payload) {
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(true)) => {
                    *constructed = ::std::option::Option::Some(#name::#variant);
                    ::std::ops::ControlFlow::Continue(())
                }
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(false)) => {
                    *failure = ::std::option::Option::Some(#error::UnitElement);
                    ::std::ops::ControlFlow::Break(())
                }
                ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => ::std::ops::ControlFlow::Break(()),
                ::std::result::Result::Err(source) => {
                    *failure = ::std::option::Option::Some(#error::UnitTraversal(source));
                    ::std::ops::ControlFlow::Break(())
                }
            }
        }
    }
}

/// The consume arm of a named variant, and the declarations of its payload: its error and its constructor.
fn named_arm(
    input: &DeriveInput,
    container: &Container<'_>,
    error: &Ident,
    index: usize,
    variant: &Variant<'_>,
    contract: SourceModelContract,
    borrowed: bool,
) -> syn::Result<(TokenStream, Vec<TokenStream>, TokenStream, TokenStream)> {
    let name = &input.ident;
    let variant_name = &variant.ident;
    let payload_error = format_ident!("{}{}PayloadError", error, variant_name);
    let suffix = if matches!(contract, SourceModelContract::Buffered) {
        "__buffered"
    } else {
        ""
    };
    let function = format_ident!(
        "__construct__{}__{}{}",
        snake_case(&name.to_string()),
        snake_case(&variant_name.to_string()),
        suffix
    );
    let failure = format_ident!("Payload{}", variant_name);
    let members = constructed_members(
        container,
        &variant.fields,
        &quote! { #payload_error },
        contract,
    )?;
    let error_declaration = named_source_error(
        name,
        &input.vis,
        &payload_error,
        &Generics::default(),
        &members.variants,
    );
    let body = constructed_body(
        &members,
        &quote! { #payload_error },
        (&quote! { payload }, &quote! { payload.node() }),
        &quote! { #name::#variant_name },
        &quote! { #name },
        false,
    );
    let constructor = quote! {
        fn #function(construction_context: ::precision_wire_model::ConstructionContext<'_, '_, '_>, payload: ::precision_wire_model::BufferedSource<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), #name>, ::precision_wire_model::ObjectModelError<#payload_error>> {
            #body
        }
    };
    let arm = quote! {
        #index => match #function(construction_context, payload) {
            ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(value)) => {
                *constructed = ::std::option::Option::Some(value);
                ::std::ops::ControlFlow::Continue(())
            }
            ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => ::std::ops::ControlFlow::Break(()),
            ::std::result::Result::Err(source) => {
                *failure = ::std::option::Option::Some(#error::#failure {
                    source: ::std::boxed::Box::new(::precision_wire_model::ModelProjectionError::Domain {
                        source: ::precision_wire_model::BufferedModelError::Domain { source },
                    }),
                });
                ::std::ops::ControlFlow::Break(())
            }
        },
    };
    let field_classification = &members.classification;
    let field_traversal = &members.diagnostic_traversal;
    let classification = quote! {
        #error::#failure { source } => source.classify(|source| match source {
            ::precision_wire_model::BufferedModelError::Acquisition { .. } => ::precision_wire_model::SourceFailureClass::Operational,
            ::precision_wire_model::BufferedModelError::Domain { source } => source.classify(|source| match source {
                #payload_error::Projection(_) => ::precision_wire_model::SourceFailureClass::Operational,
                #payload_error::Missing { .. } | #payload_error::Duplicate { .. } | #payload_error::Unknown { .. }
                | #payload_error::UnexpectedElement { .. } | #payload_error::MissingElement { .. } => ::precision_wire_model::SourceFailureClass::SemanticRejection,
                #(#field_classification)*
            }),
        }),
    };
    let traversal = quote! {
        #error::#failure { source } => source.visit_diagnostics(|source, visitor| match source {
            ::precision_wire_model::BufferedModelError::Acquisition { .. } => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
            ::precision_wire_model::BufferedModelError::Domain { source } => source.visit_diagnostics(|field, visitor| match field {
                #payload_error::Projection(_) | #payload_error::Missing { .. } | #payload_error::Duplicate { .. } | #payload_error::Unknown { .. }
                | #payload_error::UnexpectedElement { .. } | #payload_error::MissingElement { .. } => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
                #(#field_traversal)*
            }, visitor),
        }, visitor),
    };
    Ok((
        arm,
        if borrowed {
            vec![constructor]
        } else {
            vec![error_declaration, constructor]
        },
        classification,
        traversal,
    ))
}

/// Lower snake case of a Rust type or variant name, with an underscore before each interior capital.
pub(super) fn snake_case(name: &str) -> String {
    let mut snake = String::with_capacity(name.len() + 2);
    for (index, character) in name.chars().enumerate() {
        if character.is_uppercase() {
            if index > 0 {
                snake.push('_');
            }
            snake.extend(character.to_lowercase());
        } else {
            snake.push(character);
        }
    }
    snake
}

/// The buffered construction and projection impls of the enum, over the same consume arms.
fn buffered_impls(
    name: &Ident,
    error: &Ident,
    executor: &Ident,
    borrowed: bool,
    classify: &TokenStream,
    traverse: &TokenStream,
) -> TokenStream {
    let projection = if borrowed {
        TokenStream::new()
    } else {
        quote! {
            impl ::precision_wire_model::BufferedSourceModel for #name {
                type Error = #error;
                fn classify_buffered_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { #classify }
                fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #traverse }
                fn with_buffered_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::BufferedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                    let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::BufferedSourceConstruction>::construct_buffered(operation, source)? else { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); };
                    ::std::result::Result::Ok(visitor(&value).into())
                }
            }
        }
    };
    quote! {
        #projection
        impl ::precision_wire_model::BufferedSourceConstruction for #name {
            type Value = Self;

            fn construct_buffered(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, #error>, source: ::precision_wire_model::BufferedSource<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, #error> {
                #executor::construct(operation, source)
            }
        }
    }
}
