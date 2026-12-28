use super::adjacent_selection_walk::{selection_declarations, selection_walk};
use super::source_model_contract::SourceModelContract;
use super::source_parameters;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::{Container, Variant};
use serde_derive_internals::attr::TagType;
use syn::{DeriveInput, Ident};

pub(super) fn classify_failure(
    error_path: &TokenStream,
    tag_model: &Ident,
    classification: &[TokenStream],
    phantom: &TokenStream,
) -> TokenStream {
    quote! {
        match source {
            #error_path::MissingTag | #error_path::MissingContent | #error_path::DuplicateTag
            | #error_path::DuplicateContent | #error_path::UnknownMember { .. }
            | #error_path::SequenceLength { .. } | #error_path::Shape(_) => ::precision_wire_model::SourceFailureClass::SemanticRejection,
            #error_path::TagDelivery | #error_path::Projection(_) | #error_path::UnreportedTypedFailure
            | #error_path::Acquisition(_) => ::precision_wire_model::SourceFailureClass::Operational,
            #error_path::DirectTag(source) => source.classify(<#tag_model as ::precision_wire_model::SourceModel>::classify_source_failure),
            #error_path::BufferedTag(source) => source.classify(<::precision_wire_model::Buffered<#tag_model> as ::precision_wire_model::SourceModel>::classify_source_failure),
            #(#classification)*
            #phantom
        }
    }
}

pub(super) fn visit_failure_diagnostics(
    error_path: &TokenStream,
    tag_model: &Ident,
    traversal: &[TokenStream],
    phantom: &TokenStream,
) -> TokenStream {
    quote! {
        match source {
            #error_path::MissingTag | #error_path::MissingContent | #error_path::DuplicateTag
            | #error_path::DuplicateContent | #error_path::UnknownMember { .. }
            | #error_path::SequenceLength { .. } | #error_path::Shape(_)
            | #error_path::TagDelivery | #error_path::Projection(_) | #error_path::UnreportedTypedFailure
            | #error_path::Acquisition(_) => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
            #error_path::DirectTag(source) => source.visit_diagnostics(<#tag_model as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
            #error_path::BufferedTag(source) => source.visit_diagnostics(<::precision_wire_model::Buffered<#tag_model> as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
            #(#traversal)*
            #phantom
        }
    }
}

/// The executor's tag selection: the ordinal of the declared tag, read through the tag model.
#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn tag_selection(
    error_path: &TokenStream,
    tag_model: &Ident,
    variants: &[&Variant<'_>],
) -> TokenStream {
    let ordinals: Vec<_> = variants
        .iter()
        .enumerate()
        .map(|(index, variant)| {
            let ordinal = syn::LitInt::new(&index.to_string(), variant.ident.span());
            quote! { #ordinal => selected.set(::std::option::Option::Some(#index)), }
        })
        .collect();
    quote! {
        fn tag(context: &::precision_wire_model::SourceContext<'_>, occurrence: ::precision_wire_model::SourceOccurrence<'_>, buffered: bool) -> ::std::result::Result<::std::option::Option<usize>, #error_path> {
            #[derive(Debug)]
            struct InvalidTagDelivery;
            impl ::std::fmt::Display for InvalidTagDelivery {
                fn fmt(&self, formatter: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                    formatter.write_str("the tag model did not deliver a declared ordinal")
                }
            }
            impl ::std::error::Error for InvalidTagDelivery {}
            type TagDeliveryFailure = ::precision_wire_model::ProjectionVisitError<InvalidTagDelivery>;

            fn retain_ordinal(selected: &::std::cell::Cell<::std::option::Option<usize>>, index: u64) -> ::std::result::Result<::std::ops::ControlFlow<()>, InvalidTagDelivery> {
                match index { #(#ordinals)* _ => return ::std::result::Result::Err(InvalidTagDelivery) }
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()))
            }

            fn tag_failure<Domain: ::std::error::Error + 'static, Failure: ::std::error::Error + 'static>(
                cause: ::precision_wire_model::ModelVisitError<Domain, TagDeliveryFailure>,
                model: fn(::precision_wire_model::ModelProjectionError<Domain>) -> Failure,
                protocol: fn(::precision_wire_model::ProjectionError) -> Failure,
                invalid: fn() -> Failure,
            ) -> Failure {
                match cause {
                    ::precision_wire_model::ModelVisitError::Model(source) => model(source),
                    ::precision_wire_model::ModelVisitError::Visitor {
                        source: ::precision_wire_model::ProjectionVisitError::Projection { source },
                    } => protocol(source),
                    ::precision_wire_model::ModelVisitError::Visitor {
                        source: ::precision_wire_model::ProjectionVisitError::Visitor { source: InvalidTagDelivery },
                    } => invalid(),
                }
            }

            fn visit_tag<Model: ::precision_wire_model::SourceModel, Failure: ::std::error::Error + 'static>(
                context: &::precision_wire_model::SourceContext<'_>,
                occurrence: &::precision_wire_model::SourceOccurrence<'_>,
                consume: &mut dyn FnMut(&dyn ::precision_wire_model::WireValue) -> ::std::result::Result<::std::ops::ControlFlow<()>, TagDeliveryFailure>,
                model: fn(::precision_wire_model::ModelProjectionError<Model::Error>) -> Failure,
                protocol: fn(::precision_wire_model::ProjectionError) -> Failure,
                invalid: fn() -> Failure,
                local: ::std::option::Option<::std::ops::ControlFlow<()>>,
            ) -> ::std::result::Result<::precision_wire_model::Projection, Failure> {
                let map_failure = |cause| tag_failure(cause, model, protocol, invalid);
                match local {
                    ::std::option::Option::Some(::std::ops::ControlFlow::Continue(())) => {
                        return ::precision_wire_model::try_project_local_model_value::<Model, _, TagDeliveryFailure>(
                            context, occurrence, consume,
                        ).map_err(map_failure);
                    }
                    ::std::option::Option::Some(::std::ops::ControlFlow::Break(())) => {
                        return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
                    }
                    ::std::option::Option::None => {}
                }
                let bytes = ::precision_wire_model::value_model_visit_factory_bytes::<Model, _, TagDeliveryFailure>(occurrence)
                    .map_err(protocol)?;
                let factory = context.reserve(1, bytes);
                if ::precision_wire_model::projection_checkpoint().map_err(protocol)?.is_break() {
                    return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
                }
                let factory = factory.map_err(|source| protocol(source.into()))?;
                let ::std::ops::ControlFlow::Continue(bootstrap) = ::precision_wire_model::prepare_value_model_visit::<Model, ::precision_wire_model::SourceOccurrence<'_>, TagDeliveryFailure>(context).map_err(map_failure)? else {
                    return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
                };
                drop(factory);
                if ::precision_wire_model::projection_checkpoint().map_err(protocol)?.is_break() {
                    return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped);
                }
                ::precision_wire_model::try_project_model_value::<Model, _, _>(bootstrap, occurrence, consume).map_err(map_failure)
            }
            let selected = ::std::cell::Cell::new(::std::option::Option::None);
            let mut consume = |value: &dyn ::precision_wire_model::WireValue| {
                ::precision_wire_model::try_project(value, &mut |node| {
                    if let ::precision_wire_model::WireNode::Unsigned(index) = node {
                        retain_ordinal(&selected, index)
                    } else { ::std::result::Result::Err(InvalidTagDelivery) }
                }).map(::std::ops::ControlFlow::from)
            };
            let local = context.local_source_checkpoint().map_err(#error_path::Projection)?;
            let result = if matches!(local, ::std::option::Option::Some(::std::ops::ControlFlow::Continue(()))) {
                let mut consume_scalar = |index| retain_ordinal(&selected, index)
                    .map_err(|source| ::precision_wire_model::ProjectionVisitError::Visitor { source });
                if buffered {
                    ::precision_wire_model::try_project_local_model_value_with_buffered_text::<::precision_wire_model::Buffered<#tag_model>, _, _>(
                        context, &occurrence, &mut consume,
                        #tag_model::project_buffered_text, #tag_model::buffered_text_workspace, &mut consume_scalar,
                    ).map_err(|cause| tag_failure(cause, #error_path::BufferedTag, #error_path::Projection, || #error_path::TagDelivery))
                } else {
                    ::precision_wire_model::try_project_local_model_value_with_buffered_text::<#tag_model, _, _>(
                        context, &occurrence, &mut consume,
                        #tag_model::project_direct_text,
                        || ::std::result::Result::Ok(::std::mem::size_of::<::precision_wire_model::BufferedText<'_, '_, '_>>() as u64),
                        &mut consume_scalar,
                    ).map_err(|cause| tag_failure(cause, #error_path::DirectTag, #error_path::Projection, || #error_path::TagDelivery))
                }
            } else if buffered {
                visit_tag::<::precision_wire_model::Buffered<#tag_model>, _>(context, &occurrence, &mut consume, #error_path::BufferedTag, #error_path::Projection, || #error_path::TagDelivery, local)
            } else {
                visit_tag::<#tag_model, _>(context, &occurrence, &mut consume, #error_path::DirectTag, #error_path::Projection, || #error_path::TagDelivery, local)
            }?;
            if result == ::precision_wire_model::Projection::Stopped { return ::std::result::Result::Ok(::std::option::Option::None); }
            ::std::result::Result::Ok(selected.get())
        }
    }
}

/// The unknown-member arm: refused under `deny_unknown_fields`, ignored otherwise.
pub(super) fn unknown_member(error_path: &TokenStream, denied: bool) -> TokenStream {
    if denied {
        quote! { return ::std::result::Result::Err(#error_path::UnknownMember { decoded_bytes: label.utf8_len() }); }
    } else {
        quote! {}
    }
}

/// The selection declarations, the walk and the projection strategy: the one owner of the adjacent selection.
fn selection_strategy(
    error_path: &TokenStream,
    operation: &Ident,
    selection: &Ident,
    names: (&String, &String),
    denied: bool,
) -> (TokenStream, TokenStream, TokenStream) {
    let (tag, content) = names;
    let unknown = unknown_member(error_path, denied);
    (
        selection_declarations(operation, selection),
        selection_walk(error_path, operation, selection, tag, content, &unknown),
        super::adjacent_source_conversion::adjacent_source_conversion(
            error_path, selection, tag, content,
        ),
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn adjacent_enum_source(
    input: &DeriveInput,
    container: &Container<'_>,
    variants: &[Variant<'_>],
    error: &Ident,
    contract: SourceModelContract,
) -> syn::Result<TokenStream> {
    let TagType::Adjacent { tag, content } = container.attrs.tag() else {
        return Err(syn::Error::new_spanned(
            input,
            "expected an adjacent declaration",
        ));
    };
    let name = &input.ident;
    let visibility = &input.vis;
    let executor = format_ident!("__{}Executor", error);
    let envelope = format_ident!("__{}Envelope", error);
    let operation = format_ident!("{}Operation", envelope);
    let selection = format_ident!("{}Selection", envelope);
    let tag_model = format_ident!("__{}TagModel", error);
    let tag_error = format_ident!("{}Tag", error);
    let error_path = source_parameters::error_path(error, &input.generics);
    let names = super::adjacent_source_variants::AdjacentNames {
        error,
        error_path: &error_path,
        envelope: &envelope,
    };
    let variants: Vec<_> = variants
        .iter()
        .filter(|variant| !variant.attrs.skip_deserializing())
        .collect();
    let tag_declaration = super::adjacent_tag_source::adjacent_tag_source(
        &tag_model, &tag_error, visibility, &variants,
    );
    let mut generated = super::adjacent_source_variants::AdjacentSourceVariants::default();
    for (index, variant) in variants.iter().copied().enumerate() {
        generated.push(container, &names, index, variant)?;
    }
    let super::adjacent_source_variants::AdjacentSourceVariants {
        declarations,
        mut errors,
        classification,
        diagnostic_traversal,
        payloads,
        missing,
        predicates,
    } = generated;
    let unused = source_parameters::unused_parameters(&input.generics, &errors);
    let phantom_classification = if unused.is_empty() {
        TokenStream::new()
    } else {
        quote! { #error_path::Parameter(never, _) => match *never {}, }
    };
    if !unused.is_empty() {
        errors.push(source_parameters::phantom_variant(&unused));
    }
    let source_generics = source_parameters::source_bounds(&input.generics, predicates);
    let (impl_generics, type_generics, where_clause) = source_generics.split_for_impl();
    let error_generics = source_parameters::error_generics(&source_generics);
    let executor_path = if input.generics.params.is_empty() {
        quote! { #executor }
    } else {
        quote! { #executor::#type_generics }
    };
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
    let buffered = matches!(contract, SourceModelContract::Buffered);
    let envelope_declaration = super::adjacent_source_envelope::adjacent_source_envelope(&envelope);
    let (selection_declaration, walk, conversion) = selection_strategy(
        &error_path,
        &operation,
        &selection,
        (tag, content),
        container.attrs.deny_unknown_fields(),
    );
    let error_declaration = super::adjacent_source_error::adjacent_source_error(
        error,
        &tag_error,
        visibility,
        &error_generics,
        &errors,
    );
    let executor_declaration =
        source_parameters::payload_item(&syn::Visibility::Inherited, &executor, &input.generics);
    let tag_selection = tag_selection(&error_path, &tag_model, &variants);
    let field_count = super::adjacent_source_constants::ADJACENT_SEQUENCE_FIELDS;
    let classify = classify_failure(
        &error_path,
        &tag_model,
        &classification,
        &phantom_classification,
    );
    let traverse = visit_failure_diagnostics(
        &error_path,
        &tag_model,
        &diagnostic_traversal,
        &phantom_classification,
    );
    Ok(quote! {
        #(#declarations)*
        #tag_declaration
        #envelope_declaration
        #selection_declaration
        #error_declaration
        #executor_declaration
        impl #impl_generics #executor #type_generics #where_clause {
            const SEQUENCE_FIELDS: usize = #field_count;
            #tag_selection
            fn payload(context: &::precision_wire_model::SourceContext<'_>, index: usize, occurrence: ::precision_wire_model::SourceOccurrence<'_>, operation: #operation, tag: &'static str, content: &'static str, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, #error_path> {
                match index { #(#payloads)* _ => ::std::result::Result::Err(#error_path::TagDelivery) }
            }
            fn missing(context: &::precision_wire_model::SourceContext<'_>, index: usize, buffered: bool, tag: &'static str, content: &'static str, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, #error_path> {
                match index { #(#missing)* _ => ::std::result::Result::Err(#error_path::TagDelivery) }
            }
            #walk
            #conversion
        }
        impl #impl_generics #model_trait for #name #type_generics #where_clause {
            type Error = #error_path;
            fn #classification_method(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass {
                #classify
            }
            fn #traversal_method(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #traverse }
            fn #method(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: #source_input, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> { #structure #executor_path::convert(operation, source, #buffered, visitor) }
        }
    })
}
