use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::{Container, Field};
use serde_derive_internals::attr::Default as DefaultAttribute;
use syn::{DeriveInput, Ident, WherePredicate, parse_quote};

use super::named_source_fields::{FieldMode, NamedSourceFields};
use super::source_model_contract::SourceModelContract;
use super::source_parameters;
use super::source_struct_form::SourceStructForm;

/// The validated members of one constructed declaration under one contract.
pub(super) struct ConstructedMembers {
    /// Error variants of the member pass, one per participating field and the shared refusals.
    pub(super) variants: Vec<TokenStream>,
    pub(super) classification: Vec<TokenStream>,
    pub(super) diagnostic_traversal: Vec<TokenStream>,
    /// Typed slot declarations, one per participating field.
    slots: Vec<TokenStream>,
    slot_names: Vec<Ident>,
    slot_types: Vec<TokenStream>,
    validate: Vec<TokenStream>,
    names: Vec<TokenStream>,
    validate_detached: Vec<TokenStream>,
    positional: Vec<TokenStream>,
    positional_missing: Vec<TokenStream>,
    /// Field initializers of the constructed value, from the slots.
    members: Vec<TokenStream>,
    count: usize,
    unknown: TokenStream,
    unknown_detached: TokenStream,
    /// Requirements of the participating models: each is constructed, and each model is a source model.
    pub(super) predicates: Vec<WherePredicate>,
}

/// Collects the members of a named declaration for construction through `contract`.
///
/// `error_path` is the error as an expression path, with the declaration's generic arguments.
pub(super) fn constructed_members(
    container: &Container<'_>,
    fields: &[Field<'_>],
    error_path: &TokenStream,
    contract: SourceModelContract,
) -> syn::Result<ConstructedMembers> {
    for field in fields {
        super::source_field_type::source_field_rules(field)?;
    }
    let participating: Vec<&Field<'_>> = fields
        .iter()
        .filter(|field| !field.attrs.skip_deserializing())
        .collect();
    let count = participating.len();
    let mut generated = NamedSourceFields::default();
    let mut slots = Vec::with_capacity(count);
    let mut slot_names = Vec::with_capacity(count);
    let mut slot_types = Vec::with_capacity(count);
    let mut predicates = Vec::with_capacity(count);
    for (index, field) in participating.iter().enumerate() {
        let slot = field_slot(index);
        let declared = field.ty;
        let ty = contract.field_model(super::source_field_type::source_field_type(field)?);
        slots.push(quote! {
            let mut #slot: ::std::option::Option<<#ty as ::precision_wire_model::SourceConstruction>::Value> = ::std::option::Option::None;
        });
        slot_names.push(slot.clone());
        slot_types.push(quote! { <#ty as ::precision_wire_model::SourceConstruction>::Value });
        // The constructed value is the declared field type, and the owned declaration is a WireValue.
        predicates
            .push(parse_quote!(#ty: ::precision_wire_model::SourceConstruction<Value = #declared>));
        predicates.push(parse_quote!(#declared: ::precision_wire_model::WireValue));
        generated.push(
            field,
            index,
            count,
            error_path,
            contract,
            &FieldMode::Constructed { slot },
        )?;
    }
    let NamedSourceFields {
        variants,
        classification,
        diagnostic_traversal,
        validate,
        names,
        validate_detached,
        positional,
        positional_missing,
        predicates: model_predicates,
        ..
    } = generated;
    predicates.extend(model_predicates);
    let mut members = Vec::with_capacity(fields.len());
    for field in fields {
        members.push(member_initializer(
            field,
            error_path,
            &participating,
            contract,
        )?);
    }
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
    Ok(ConstructedMembers {
        variants,
        classification,
        diagnostic_traversal,
        slots,
        slot_names,
        slot_types,
        validate,
        names,
        validate_detached,
        positional,
        positional_missing,
        members,
        count,
        unknown,
        unknown_detached,
        predicates,
    })
}

/// The construction body: member pass over `source`, then the constructor of the typed value.
///
/// `source` supplies the captured argument and the expression of its node.
/// `constructor` is the path that builds the value.
#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn constructed_body(
    members: &ConstructedMembers,
    error_path: &TokenStream,
    source: (&TokenStream, &TokenStream),
    constructor: &TokenStream,
    output: &TokenStream,
    report_to_model: bool,
) -> TokenStream {
    let ConstructedMembers {
        slots,
        slot_names,
        slot_types,
        validate,
        names,
        validate_detached,
        positional,
        positional_missing,
        members: initializers,
        count,
        unknown,
        unknown_detached,
        ..
    } = members;
    let mismatch = SourceStructForm::MapOrSequence.mismatch();
    let (source_capture, source_node) = source;
    let operation_type = quote! {
        ::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ObjectModelError<#error_path>>
    };
    let (operation, raw_operation_bytes) = if report_to_model {
        (quote! { let operation = model_operation; }, quote! { 0 })
    } else {
        (
            quote! { let operation = &::precision_wire_model::ModelOperation::raw_construction(construction_context); },
            quote! { ::std::mem::size_of::<#operation_type>() },
        )
    };
    let validation_state = quote! {
        (&#operation_type, #(&mut ::std::option::Option<#slot_types>,)* &mut ::std::option::Option<::precision_wire_model::ObjectModelError<#error_path>>, usize)
    };
    let failure_index = syn::Index::from(*count + 1);
    let position_index = syn::Index::from(*count + 2);
    let element_validation = if positional.is_empty() {
        quote! {
            ::std::result::Result::Err(#error_path::UnexpectedElement { expected_fields: #count, index: *position })
        }
    } else {
        quote! {
            match *position {
                #(#positional)*
                index => return ::std::result::Result::Err(#error_path::UnexpectedElement { expected_fields: #count, index }),
            }
            *position += 1;
            ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()))
        }
    };
    quote! {
        if ::precision_wire_model::projection_checkpoint()?.is_break() {
            return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
        }
        let field_walk = ::precision_wire_model::checked_workspace_size(0, &[
            ::std::mem::size_of::<::std::option::Option<::precision_wire_model::ObjectModelError<#error_path>>>(),
            ::std::mem::size_of::<#validation_state>(),
            ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_path>>>(),
        ])?;
        let value_delivery = ::precision_wire_model::checked_workspace_size(0, &[
            ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), #output>, ::precision_wire_model::ObjectModelError<#error_path>>>(),
            ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::std::ops::ControlFlow<(), #output>>, ::precision_wire_model::ObjectModelError<#error_path>>>(),
        ])?;
        // The completed field walk releases its cursor and typed reply before
        // the constructor transfers the value through its enclosing operation.
        let bytes = ::precision_wire_model::checked_workspace_size(field_walk.max(value_delivery), &[
            #raw_operation_bytes,
            ::std::mem::size_of_val(&#source_capture),
            ::std::mem::size_of::<::precision_wire_model::SourceNode<'_>>(),
            ::std::mem::size_of::<::std::option::Option<::precision_wire_model::TypedFailureCapture>>(),
            ::std::mem::size_of::<&::precision_wire_model::TypedFailureCapture>(),
            #(::std::mem::size_of::<::std::option::Option<#slot_types>>(),)*
        ])?;
        #operation
        operation.with_local_construction(bytes, move |capture| {
            let source: ::precision_wire_model::SourceNode<'_> = #source_node;
            #(#slots)*
            let mut validation_failure = ::std::option::Option::None;
            match source {
                ::precision_wire_model::SourceNode::Object(object) => {
                    let mut state: #validation_state = (operation, #(&mut #slot_names,)* &mut validation_failure, 0);
                    let visitor = |state: &mut #validation_state, member: ::precision_wire_model::WireText<'_>, occurrence: ::precision_wire_model::SourceOccurrence<'_>| -> ::std::result::Result<::std::ops::ControlFlow<()>, #error_path> {
                        let (operation, #(#slot_names,)* _, _) = state;
                        let operation = *operation;
                        let context = operation.context();
                        let _ = (operation, context, &member, occurrence);
                        #(let #slot_names = &mut **#slot_names;)*
                        #(#validate)*
                        #unknown
                    };
                    let visit_detached = |state: &mut #validation_state, member: ::precision_wire_model::DeclaredSourceMember, occurrence: ::precision_wire_model::SourceOccurrence<'_>| -> ::std::result::Result<::std::ops::ControlFlow<()>, #error_path> {
                        let index = match member {
                            ::precision_wire_model::DeclaredSourceMember::Known(index) => index,
                            ::precision_wire_model::DeclaredSourceMember::Unknown(decoded_bytes) => {
                                let _ = decoded_bytes;
                                return #unknown_detached;
                            }
                        };
                        let (operation, #(#slot_names,)* _, _) = state;
                        let operation = *operation;
                        let context = operation.context();
                        let _ = (operation, context, occurrence);
                        #(let #slot_names = &mut **#slot_names;)*
                        match index {
                            #(#validate_detached,)*
                            _ => unreachable!("field index originated from the declaration"),
                        }
                    };
                    let finish = |_: &mut #validation_state| -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_path>> { ::std::result::Result::Ok(::precision_wire_model::Projection::Completed) };
                    let failure = |state: &mut #validation_state, source| { *state.#failure_index = ::std::option::Option::Some(source); };
                    let outcome = if object.can_step_members() {
                        ::precision_wire_model::visit_declared_members(
                            operation.context(), capture, object, &mut state, &[#(#names),*],
                            visit_detached, finish, failure, #error_path::Projection,
                        )
                    } else {
                        ::precision_wire_model::IndexedMemberPreparation::visit_locally(
                            operation.context(), capture, object, state, visitor, finish, failure,
                            ::precision_wire_model::ObjectModelError::Projection,
                        )
                    };
                    if let ::std::option::Option::Some(source) = validation_failure {
                        ::std::mem::drop(outcome);
                        return ::std::result::Result::Err(source);
                    }
                    let outcome = outcome?;
                    if outcome == ::precision_wire_model::Projection::Stopped { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
                }
                ::precision_wire_model::SourceNode::Sequence(sequence) => {
                    let state: #validation_state = (operation, #(&mut #slot_names,)* &mut validation_failure, 0);
                    let visitor = |state: &mut #validation_state, occurrence: ::precision_wire_model::SourceOccurrence<'_>| -> ::std::result::Result<::std::ops::ControlFlow<()>, #error_path> {
                        let (operation, #(#slot_names,)* _, position) = state;
                        let operation = *operation;
                        let context = operation.context();
                        let _ = (operation, context, occurrence);
                        #(let #slot_names = &mut **#slot_names;)*
                        #element_validation
                    };
                    let finish = |state: &mut #validation_state| -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_path>> {
                        let position = state.#position_index;
                        let _ = position;
                        #(#positional_missing)*
                        ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)
                    };
                    let failure = |state: &mut #validation_state, source| { *state.#failure_index = ::std::option::Option::Some(source); };
                    let outcome = ::precision_wire_model::IndexedElementPreparation::visit_locally(
                        operation.context(), capture, sequence, state, visitor, finish, failure,
                        ::precision_wire_model::ObjectModelError::Projection,
                    );
                    if let ::std::option::Option::Some(source) = validation_failure {
                        ::std::mem::drop(outcome);
                        return ::std::result::Result::Err(source);
                    }
                    let outcome = outcome?;
                    if outcome == ::precision_wire_model::Projection::Stopped { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
                }
                _ => return match capture.capture() {
                    ::std::result::Result::Ok(true) => ::std::result::Result::Err(#mismatch.into()),
                    ::std::result::Result::Ok(false) => ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                    ::std::result::Result::Err(source) => ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Projection(source)),
                },
            }
            ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(#constructor { #(#initializers)* }))
        }, |source| match source {
            ::precision_wire_model::ProjectionError::Scratch(source) => ::precision_wire_model::ObjectModelError::Scratch(source),
            source => ::precision_wire_model::ObjectModelError::Projection(source),
        }, || ::precision_wire_model::ObjectModelError::UnreportedTypedFailure)
    }
}

/// Generates the constructed direct form of a named struct: its error, construction and projection.
pub(super) fn named_constructed_source(
    input: &DeriveInput,
    container: &Container<'_>,
    fields: &[Field<'_>],
    error_name: &Ident,
    borrowed: bool,
) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let visibility = &input.vis;
    let error_path = source_parameters::error_path(error_name, &input.generics);
    let error_type = source_parameters::error_type(error_name, &input.generics);
    let mut members =
        constructed_members(container, fields, &error_path, SourceModelContract::Direct)?;
    let generics = source_parameters::source_bounds(&input.generics, bounds_of(input, &members));
    let (implementation, arguments, conditions) = generics.split_for_impl();
    let error_declaration = super::named_source_error::named_source_error(
        name,
        visibility,
        error_name,
        &source_parameters::error_generics(&generics),
        &members.variants,
    );
    let body = constructed_body(
        &members,
        &error_path,
        (&quote! { source }, &quote! { source }),
        &quote! { Self },
        &quote! { Self },
        true,
    );
    let unused = source_parameters::unused_parameters(&input.generics, &members.variants);
    let phantom_classification = if unused.is_empty() {
        TokenStream::new()
    } else {
        quote! { #error_path::Parameter(never, _) => match *never {}, }
    };
    let classification = &members.classification;
    let diagnostic_traversal = &members.diagnostic_traversal;
    if !unused.is_empty() {
        members
            .variants
            .push(source_parameters::phantom_variant(&unused));
    }
    let projection = if borrowed {
        super::named_source::named_source(
            input,
            container,
            fields,
            error_name,
            SourceModelContract::Direct,
        )?
    } else {
        quote! {
        #error_declaration
        impl #implementation ::precision_wire_model::SourceModel for #name #arguments #conditions {
            type Error = ::precision_wire_model::ObjectModelError<#error_type>;
            fn classify_source_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass {
                source.classify(|source| match source {
                    #error_path::Projection(_) => ::precision_wire_model::SourceFailureClass::Operational,
                    #error_path::Missing { .. } | #error_path::Duplicate { .. } | #error_path::Unknown { .. }
                    | #error_path::UnexpectedElement { .. } | #error_path::MissingElement { .. } => ::precision_wire_model::SourceFailureClass::SemanticRejection,
                    #(#classification)*
                    #phantom_classification
                })
            }
            fn visit_source_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                source.visit_diagnostics(|field, visitor| match field {
                    #error_path::Projection(_) | #error_path::Missing { .. } | #error_path::Duplicate { .. } | #error_path::Unknown { .. }
                    | #error_path::UnexpectedElement { .. } | #error_path::MissingElement { .. } => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
                    #(#diagnostic_traversal)*
                    #phantom_classification
                }, visitor)
            }
            fn direct_validation() -> ::std::option::Option<::precision_wire_model::DirectSourceValidation<Self::Error>> {
                ::std::option::Option::Some(|operation, source| {
                    {
                        let ::std::ops::ControlFlow::Continue(_value) = <Self as ::precision_wire_model::SourceConstruction>::construct_direct(operation, source)? else {
                            return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                        };
                    }
                    ::std::result::Result::Ok(::precision_wire_model::projection_checkpoint()?)
                })
            }
            fn with_source(model_operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::SourceNode<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::SourceConstruction>::construct_direct(model_operation, source)? else { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); };
                ::std::result::Result::Ok(visitor(&value).into())
            }
        }
        }
    };
    Ok(quote! {
        #projection
        impl #implementation ::precision_wire_model::SourceConstruction for #name #arguments #conditions {
            type Value = Self;

            fn construct_direct(model_operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ObjectModelError<#error_type>>, source: ::precision_wire_model::SourceNode<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, ::precision_wire_model::ObjectModelError<#error_type>> {
                #body
            }
        }
    })
}

/// One field initializer of the constructed value, from its slot or its missing value.
fn member_initializer(
    field: &Field<'_>,
    error_path: &TokenStream,
    participating: &[&Field<'_>],
    contract: SourceModelContract,
) -> syn::Result<TokenStream> {
    let member = &field.original.ident;
    let Some(member) = member else {
        return Err(syn::Error::new_spanned(
            field.original,
            "constructed source declarations require named fields",
        ));
    };
    if field.attrs.skip_deserializing() {
        return Ok(quote! {
            #member: {
                let value = ::std::default::Default::default();
                if ::precision_wire_model::projection_checkpoint()?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                value
            },
        });
    }
    let index = participating
        .iter()
        .position(|candidate| std::ptr::eq(*candidate, field))
        .ok_or_else(|| syn::Error::new_spanned(member, "field is not participating"))?;
    let declared = field.ty;
    let ty = contract.field_model(super::source_field_type::source_field_type(field)?);
    let decoded_name = field.attrs.name().deserialize_name();
    let slot = field_slot(index);
    let missing = if matches!(field.attrs.default(), DefaultAttribute::Default) {
        // The owned default of the declared type: a buffered field model has no default of its own.
        quote! {
            {
                let value = <#declared as ::std::default::Default>::default();
                if ::precision_wire_model::projection_checkpoint()?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                value
            }
        }
    } else {
        quote! {
            {
                let value = <#ty as ::precision_wire_model::SourceConstruction>::construct_missing();
                if ::precision_wire_model::projection_checkpoint()?.is_break() {
                    return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                }
                match value {
                    ::std::option::Option::Some(value) => value,
                    ::std::option::Option::None => return match capture.capture() {
                        ::std::result::Result::Ok(true) => ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #error_path::Missing { field: #decoded_name } }),
                        ::std::result::Result::Ok(false) => ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                        ::std::result::Result::Err(source) => ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Projection(source)),
                    },
                }
            }
        }
    };
    Ok(quote! {
        #member: match #slot {
            ::std::option::Option::Some(value) => value,
            ::std::option::Option::None => #missing,
        },
    })
}

/// The construction-local slot that holds the constructed value of one participating field.
fn field_slot(index: usize) -> Ident {
    format_ident!("__field_{}", index)
}

/// Generates the constructed buffered form of a named struct: its buffered construction and projection.
pub(super) fn named_constructed_buffered(
    input: &DeriveInput,
    container: &Container<'_>,
    fields: &[Field<'_>],
    error_name: &Ident,
    borrowed: bool,
) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let visibility = &input.vis;
    let error_path = source_parameters::error_path(error_name, &input.generics);
    let error_type = source_parameters::error_type(error_name, &input.generics);
    let mut members = constructed_members(
        container,
        fields,
        &error_path,
        SourceModelContract::Buffered,
    )?;
    let generics = source_parameters::source_bounds(&input.generics, bounds_of(input, &members));
    let (implementation, arguments, conditions) = generics.split_for_impl();
    let error_declaration = super::named_source_error::named_source_error(
        name,
        visibility,
        error_name,
        &source_parameters::error_generics(&generics),
        &members.variants,
    );
    let body = constructed_body(
        &members,
        &error_path,
        (&quote! { source }, &quote! { source.node() }),
        &quote! { Self },
        &quote! { Self },
        true,
    );
    let unused = source_parameters::unused_parameters(&input.generics, &members.variants);
    let phantom_classification = if unused.is_empty() {
        TokenStream::new()
    } else {
        quote! { #error_path::Parameter(never, _) => match *never {}, }
    };
    let classification = &members.classification;
    let diagnostic_traversal = &members.diagnostic_traversal;
    if !unused.is_empty() {
        members
            .variants
            .push(source_parameters::phantom_variant(&unused));
    }
    let projection = if borrowed {
        super::named_source::named_source(
            input,
            container,
            fields,
            error_name,
            SourceModelContract::Buffered,
        )?
    } else {
        quote! {
        #error_declaration
        impl #implementation ::precision_wire_model::BufferedSourceModel for #name #arguments #conditions {
            type Error = ::precision_wire_model::ObjectModelError<#error_type>;
            fn classify_buffered_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass {
                source.classify(|source| match source {
                    #error_path::Projection(_) => ::precision_wire_model::SourceFailureClass::Operational,
                    #error_path::Missing { .. } | #error_path::Duplicate { .. } | #error_path::Unknown { .. }
                    | #error_path::UnexpectedElement { .. } | #error_path::MissingElement { .. } => ::precision_wire_model::SourceFailureClass::SemanticRejection,
                    #(#classification)*
                    #phantom_classification
                })
            }
            fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                source.visit_diagnostics(|field, visitor| match field {
                    #error_path::Projection(_) | #error_path::Missing { .. } | #error_path::Duplicate { .. } | #error_path::Unknown { .. }
                    | #error_path::UnexpectedElement { .. } | #error_path::MissingElement { .. } => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
                    #(#diagnostic_traversal)*
                    #phantom_classification
                }, visitor)
            }
            fn with_buffered_source(model_operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::BufferedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> {
                let ::std::ops::ControlFlow::Continue(value) = <Self as ::precision_wire_model::BufferedSourceConstruction>::construct_buffered(model_operation, source)? else { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); };
                ::std::result::Result::Ok(visitor(&value).into())
            }
        }
        }
    };
    Ok(quote! {
        #projection
        impl #implementation ::precision_wire_model::BufferedSourceConstruction for #name #arguments #conditions {
            type Value = Self;

            fn construct_buffered(model_operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ObjectModelError<#error_type>>, source: ::precision_wire_model::BufferedSource<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), Self>, ::precision_wire_model::ObjectModelError<#error_type>> {
                #body
            }
        }
    })
}

/// The bounds of the impls: a non-generic declaration carries none, and a generic one carries its members' bounds.
fn bounds_of(input: &DeriveInput, members: &ConstructedMembers) -> Vec<WherePredicate> {
    if input.generics.params.is_empty() {
        Vec::new()
    } else {
        members.predicates.clone()
    }
}
