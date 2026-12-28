use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use serde_derive_internals::ast::Variant;
use syn::Ident;

#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn adjacent_tag_source(
    model: &Ident,
    error: &Ident,
    visibility: &syn::Visibility,
    variants: &[&Variant<'_>],
) -> TokenStream {
    let executor = format_ident!("{}Executor", model);
    let state = format_ident!("{}SelectionState", model);
    let cardinality = format_ident!("{}MemberCardinality", model);
    let count_state = format_ident!("{}CountState", model);
    let selectors = |buffered: bool| {
        variants.iter().enumerate().map(|(index, variant)| {
        let name = variant.attrs.name().deserialize_name();
        let ordinal = syn::LitInt::new(&index.to_string(), variant.ident.span());
        let check = if buffered {
            quote! { label.try_equals(#name) }
        } else {
            quote! { label.try_equals_in(#name, context) }
        };
        quote! {
            let matched = match #check.map_err(|source| ::precision_wire_model::ObjectModelError::Declaration { source: #error::Projection(source) })? {
                ::std::ops::ControlFlow::Continue(matched) => matched,
                ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
            };
            if matched { return ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(#ordinal)); }
        }
    }).collect::<Vec<_>>()
    };
    let names = selectors(false);
    let buffered_names = selectors(true);
    let members: Vec<_> = variants
        .iter()
        .enumerate()
        .map(|(index, variant)| {
            let name = variant.attrs.name().deserialize_name();
            let ordinal = syn::LitInt::new(&index.to_string(), variant.ident.span());
            quote! {
                let matched = match label.try_equals_in(#name, context).map_err(#error::Projection)? {
                    ::std::ops::ControlFlow::Continue(matched) => matched,
                    ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                };
                if matched { *selected = ::std::option::Option::Some(#ordinal); }
            }
        })
        .collect();
    quote! {
        #[doc = "Declared adjacent enum tag conversion failures."]
        #[derive(::std::fmt::Debug, ::thiserror::Error)]
        #visibility enum #error {
            #[doc = "Original text projection protocol failure."]
            #[error("enum tag text projection failed")] Projection(#[source] ::precision_wire_model::ProjectionError),
            #[doc = "No enum-object variant member was supplied."]
            #[error("enum tag object is empty")] Missing,
            #[doc = "More than one enum-object variant member was supplied."]
            #[error("enum tag object has an extra member")] Excess,
            #[doc = "Variant name is absent from the original declaration."]
            #[error("unknown enum tag has {decoded_bytes} decoded bytes")] Unknown { #[doc = "Complete borrowed decoded name length."] decoded_bytes: usize },
            #[doc = "Original direct unit operation failure."]
            #[error("enum tag unit payload failed")] Direct(#[source] ::precision_wire_model::ModelProjectionError<<() as ::precision_wire_model::SourceModel>::Error>),
            #[doc = "Original acquired unit operation failure."]
            #[error("acquired enum tag unit payload failed")] Buffered(#[source] ::precision_wire_model::ModelProjectionError<<::precision_wire_model::Buffered<()> as ::precision_wire_model::SourceModel>::Error>),
        }
        struct #model;
        struct #executor;
        #[derive(::std::fmt::Debug, ::thiserror::Error)]
        enum #cardinality {
            #[error("enum tag object is empty")] Missing,
            #[error("enum tag object has an extra member")] Excess,
        }
        struct #count_state<'state> {
            seen: bool,
            failure: &'state mut ::std::option::Option<::precision_wire_model::ObjectModelError<#cardinality>>,
        }
        struct #state<'state, 'account> {
            context: &'state ::precision_wire_model::SourceContext<'account>,
            selected: &'state mut ::std::option::Option<u64>,
            failure: &'state mut ::std::option::Option<::precision_wire_model::ObjectModelError<#error>>,
            buffered: bool,
        }
        impl #executor {
            fn classify_failure(source: &::precision_wire_model::ObjectModelError<#error>) -> ::precision_wire_model::SourceFailureClass {
                source.classify(|source| match source {
                    #error::Projection(_) => ::precision_wire_model::SourceFailureClass::Operational,
                    #error::Missing | #error::Excess | #error::Unknown { .. } => ::precision_wire_model::SourceFailureClass::SemanticRejection,
                    #error::Direct(source) => source.classify(<() as ::precision_wire_model::SourceModel>::classify_source_failure),
                    #error::Buffered(source) => source.classify(<::precision_wire_model::Buffered<()> as ::precision_wire_model::SourceModel>::classify_source_failure),
                })
            }
            fn visit_failure_diagnostics(source: &mut ::precision_wire_model::ObjectModelError<#error>, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> {
                source.visit_diagnostics(|source, visitor| match source {
                    #error::Projection(_) | #error::Missing | #error::Excess | #error::Unknown { .. } => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())),
                    #error::Direct(source) => source.visit_diagnostics(<() as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
                    #error::Buffered(source) => source.visit_diagnostics(<::precision_wire_model::Buffered<()> as ::precision_wire_model::SourceModel>::visit_source_failure_diagnostics, visitor),
                }, visitor)
            }
            fn ignore_unit(_: &dyn ::precision_wire_model::WireValue) -> ::std::ops::ControlFlow<()> {
                ::std::ops::ControlFlow::Continue(())
            }

            fn count_member(state: &mut #count_state<'_>, _: ::precision_wire_model::WireText<'_>, _: ::precision_wire_model::SourceOccurrence<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, #cardinality> {
                if ::std::mem::replace(&mut state.seen, true) { return ::std::result::Result::Err(#cardinality::Excess); }
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()))
            }

            fn select_member(state: &mut #state<'_, '_>, label: ::precision_wire_model::WireText<'_>, occurrence: ::precision_wire_model::SourceOccurrence<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, #error> {
                let context = state.context;
                let selected = &mut *state.selected;
                if selected.is_some() { return ::std::result::Result::Err(#error::Excess); }
                #(#members)*
                if selected.is_none() { return ::std::result::Result::Err(#error::Unknown { decoded_bytes: label.utf8_len() }); }
                let mut ignore: fn(&dyn ::precision_wire_model::WireValue) -> ::std::ops::ControlFlow<()> = Self::ignore_unit;
                let outcome = if state.buffered {
                    ::precision_wire_model::project_model_value::<::precision_wire_model::Buffered<()>, _>(context, &occurrence, &mut ignore).map_err(#error::Buffered)?
                } else {
                    ::precision_wire_model::project_model_value::<(), _>(context, &occurrence, &mut ignore).map_err(#error::Direct)?
                };
                ::std::result::Result::Ok(outcome.into())
            }

            fn finish_count(state: &mut #count_state<'_>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#cardinality>> {
                if !state.seen { return ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #cardinality::Missing }); }
                ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)
            }

            fn count_failed(state: &mut #count_state<'_>, source: ::precision_wire_model::ObjectModelError<#cardinality>) {
                *state.failure = ::std::option::Option::Some(source);
            }

            fn finish_selection(state: &mut #state<'_, '_>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error>> {
                if state.selected.is_none() { return ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #error::Missing }); }
                ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)
            }

            fn failed(state: &mut #state<'_, '_>, source: ::precision_wire_model::ObjectModelError<#error>) {
                *state.failure = ::std::option::Option::Some(source);
            }

            fn convert(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, ::precision_wire_model::ObjectModelError<#error>>, source: ::precision_wire_model::SourceNode<'_>, buffered: bool, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error>> {
                let context = operation.context();
                if ::precision_wire_model::projection_checkpoint()?.is_break() { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); }
                let bytes = match &source {
                    ::precision_wire_model::SourceNode::Text(_) => Self::text_workspace_bytes(),
                    _ => Self::object_workspace_bytes(),
                }.map_err(::precision_wire_model::ObjectModelError::Projection)?;
                let memory = context.reserve(1, bytes);
                if ::precision_wire_model::projection_checkpoint()?.is_break() { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); }
                let memory = memory?;
                let checked = match source {
                    ::precision_wire_model::SourceNode::Text(label) =>
                        ::precision_wire_model::with_typed_failure_state((context, label, visitor, &memory), Self::convert_text_captured),
                    ::precision_wire_model::SourceNode::Object(object) =>
                        ::precision_wire_model::with_typed_failure_state((context, object, buffered, visitor, &memory), Self::convert_object_captured),
                    source => ::precision_wire_model::with_typed_failure_scope(|capture| {
                        let cause = ::precision_wire_model::SourceShapeError::MismatchChoices {
                            expected: &[::precision_wire_model::SourceShape::Text, ::precision_wire_model::SourceShape::Object],
                            found: source.shape(),
                        };
                        Self::capture_outcome(capture, ::std::result::Result::Err(cause.into()), ::precision_wire_model::Projection::Stopped)
                    }),
                };
                let outcome = checked.map_err(|error| match error {
                    ::precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
                    ::precision_wire_model::TypedFailureBoundaryError::Unreported => ::precision_wire_model::ObjectModelError::UnreportedTypedFailure,
                });
                let outcome = match outcome {
                    ::std::result::Result::Err(source) => operation.fail(source).map(|_| ::precision_wire_model::Projection::Stopped),
                    outcome => outcome,
                };
                drop(memory);
                if outcome.is_ok() && ::precision_wire_model::projection_checkpoint()?.is_break() { return ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped); }
                outcome
            }

            fn object_workspace_bytes() -> ::std::result::Result<u64, ::precision_wire_model::ProjectionError> {
                type Error = ::precision_wire_model::ObjectModelError<#error>;
                type Reply = ::std::result::Result<::precision_wire_model::Projection, Error>;
                type Boundary = ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::TypedFailureBoundaryError<Error>>;
                type ObjectState<'call, 'source, 'account, 'visitor> = (
                    &'call ::precision_wire_model::SourceContext<'account>,
                    &'source ::precision_wire_model::SourceObject<'source>,
                    bool,
                    &'call mut ::precision_wire_model::ModelVisitor<'visitor>,
                );
                let completion = ::std::mem::size_of::<Reply>()
                    .max(::std::mem::size_of::<Boundary>())
                    .max(::std::mem::size_of::<Error>()
                        + ::std::mem::size_of::<::std::result::Result<bool, ::precision_wire_model::ProjectionError>>());
                let payload = ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ModelProjectionError<<() as ::precision_wire_model::SourceModel>::Error>>>()
                    .max(::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ModelProjectionError<<::precision_wire_model::Buffered<()> as ::precision_wire_model::SourceModel>::Error>>>());
                let indexed_reply = ::std::mem::size_of::<::std::option::Option<Error>>()
                    + ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ProjectionError>>();
                let indexed = ::std::mem::size_of::<::std::option::Option<u64>>()
                    + ::std::mem::size_of::<#state<'_, '_>>()
                    + payload.max(indexed_reply)
                    + ::std::mem::size_of::<fn(&dyn ::precision_wire_model::WireValue) -> ::std::ops::ControlFlow<()>>();
                let counting = ::std::mem::size_of::<#count_state<'_>>()
                    + ::std::mem::size_of::<::std::option::Option<::precision_wire_model::ObjectModelError<#cardinality>>>()
                    + ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ProjectionError>>();
                let guard = ::std::mem::size_of::<::precision_wire_model::ScratchGrant<'_>>();
                let setup = ::std::mem::size_of::<::precision_wire_model::SourceNode<'_>>()
                    + ::std::mem::size_of::<::std::result::Result<::precision_wire_model::ScratchGrant<'_>, ::precision_wire_model::ScratchRefusal>>()
                        .saturating_sub(guard);
                // Object inputs move into the inner scope. The selected
                // member result is consumed before the terminal cause moves.
                ::precision_wire_model::checked_workspace_size(0, &[
                    guard,
                    ::std::mem::size_of::<ObjectState<'_, '_, '_, '_>>(),
                    ::std::mem::size_of::<&::precision_wire_model::ScratchGrant<'_>>(),
                    ::std::mem::size_of::<::precision_wire_model::TypedFailureCapture>(),
                    ::std::mem::size_of::<&::precision_wire_model::TypedFailureCapture>(),
                    ::std::mem::size_of::<fn(&::precision_wire_model::TypedFailureCapture, ObjectState<'_, '_, '_, '_>) -> Reply>(),
                    completion.max(indexed).max(counting).max(setup),
                ])
            }

            fn text_workspace_bytes() -> ::std::result::Result<u64, ::precision_wire_model::ProjectionError> {
                type Error = ::precision_wire_model::ObjectModelError<#error>;
                type Reply = ::std::result::Result<::precision_wire_model::Projection, Error>;
                type Boundary = ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::TypedFailureBoundaryError<Error>>;
                let capture_reply = ::std::mem::size_of::<Error>()
                    .saturating_add(::std::mem::size_of::<::std::result::Result<bool, ::precision_wire_model::ProjectionError>>());
                let reply = ::std::mem::size_of::<Reply>()
                    .max(::std::mem::size_of::<Boundary>())
                    .max(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), bool>, ::precision_wire_model::ProjectionError>>())
                    .max(capture_reply);
                // The original nested failure scopes still select and transfer
                // one verdict. Their label and visitor move into the inner scope.
                ::precision_wire_model::checked_workspace_size(0, &[
                    2 * ::std::mem::size_of::<::precision_wire_model::TypedFailureCapture>(),
                    ::std::mem::size_of::<(&::precision_wire_model::TypedFailureCapture, &::precision_wire_model::TypedFailureCapture)>(),
                    ::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, ::precision_wire_model::WireText<'_>, &mut ::precision_wire_model::ModelVisitor<'_>, &::precision_wire_model::ScratchGrant<'_>)>(),
                    ::std::mem::size_of::<fn(&::precision_wire_model::TypedFailureCapture, (&::precision_wire_model::SourceContext<'_>, ::precision_wire_model::WireText<'_>, &mut ::precision_wire_model::ModelVisitor<'_>, &::precision_wire_model::ScratchGrant<'_>)) -> Reply>(),
                    ::std::mem::size_of::<fn(&::precision_wire_model::TypedFailureCapture, (&::precision_wire_model::SourceContext<'_>, ::precision_wire_model::WireText<'_>, &mut ::precision_wire_model::ModelVisitor<'_>)) -> Reply>(),
                    ::std::mem::size_of::<::std::result::Result<::precision_wire_model::ScratchGrant<'_>, ::precision_wire_model::ScratchRefusal>>(),
                    ::std::mem::size_of::<::precision_wire_model::WireText<'_>>(),
                    ::std::mem::size_of::<u64>(),
                    reply,
                ])
            }

            fn convert_text_captured(capture: &::precision_wire_model::TypedFailureCapture, (context, label, visitor, _memory): (&::precision_wire_model::SourceContext<'_>, ::precision_wire_model::WireText<'_>, &mut ::precision_wire_model::ModelVisitor<'_>, &::precision_wire_model::ScratchGrant<'_>)) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error>> {
                let outcome = ::precision_wire_model::with_typed_failure_state((context, label, visitor), Self::convert_text).map_err(|error| match error {
                    ::precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
                    ::precision_wire_model::TypedFailureBoundaryError::Unreported => ::precision_wire_model::ObjectModelError::UnreportedTypedFailure,
                });
                Self::capture_outcome(capture, outcome, ::precision_wire_model::Projection::Stopped)
            }

            fn convert_text(_: &::precision_wire_model::TypedFailureCapture, (context, label, visitor): (&::precision_wire_model::SourceContext<'_>, ::precision_wire_model::WireText<'_>, &mut ::precision_wire_model::ModelVisitor<'_>)) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error>> {
                match Self::select_text(context, label)? {
                    ::std::ops::ControlFlow::Continue(ordinal) => ::std::result::Result::Ok(visitor(&ordinal).into()),
                    ::std::ops::ControlFlow::Break(()) => ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped),
                }
            }

            fn select_text(context: &::precision_wire_model::SourceContext<'_>, label: ::precision_wire_model::WireText<'_>) -> ::std::result::Result<::std::ops::ControlFlow<(), u64>, ::precision_wire_model::ObjectModelError<#error>> {
                #(#names)*
                ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #error::Unknown { decoded_bytes: label.utf8_len() } })
            }

            fn convert_object_captured<'source>(capture: &::precision_wire_model::TypedFailureCapture, (context, object, buffered, visitor, _memory): (&::precision_wire_model::SourceContext<'_>, &'source ::precision_wire_model::SourceObject<'source>, bool, &mut ::precision_wire_model::ModelVisitor<'_>, &::precision_wire_model::ScratchGrant<'_>)) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error>> {
                let outcome = Self::convert_object(capture, (context, object, buffered, visitor));
                Self::capture_outcome(capture, outcome, ::precision_wire_model::Projection::Stopped)
            }

            fn capture_outcome<Output>(capture: &::precision_wire_model::TypedFailureCapture, outcome: ::std::result::Result<Output, ::precision_wire_model::ObjectModelError<#error>>, stopped: Output) -> ::std::result::Result<Output, ::precision_wire_model::ObjectModelError<#error>> {
                match outcome {
                    ::std::result::Result::Err(source) => match capture.capture() {
                        ::std::result::Result::Ok(true) => ::std::result::Result::Err(source),
                        ::std::result::Result::Ok(false) if capture.owns_stop() => ::std::result::Result::Err(source),
                        ::std::result::Result::Ok(false) => ::std::result::Result::Ok(stopped),
                        ::std::result::Result::Err(protocol) => match &source {
                            ::precision_wire_model::ObjectModelError::Members(
                                ::precision_wire_model::CollectionSourceError::Producer(selected)
                                | ::precision_wire_model::CollectionSourceError::Projection { source: selected, .. },
                            ) if *selected == protocol => ::std::result::Result::Err(source),
                            _ => ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Projection(protocol)),
                        },
                    },
                    ::std::result::Result::Ok(outcome) => ::std::result::Result::Ok(outcome),
                }
            }

            fn convert_object<'source>(capture: &::precision_wire_model::TypedFailureCapture, (context, object, buffered, visitor): (&::precision_wire_model::SourceContext<'_>, &'source ::precision_wire_model::SourceObject<'source>, bool, &mut ::precision_wire_model::ModelVisitor<'_>)) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error>> {
                let producer_failure = |source| ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source));
                if buffered {
                    let mut failure = ::std::option::Option::None;
                    let state = #count_state { seen: false, failure: &mut failure };
                    let outcome = ::precision_wire_model::IndexedMemberPreparation::visit_with_projected_failure(
                        context, capture, object, state, Self::count_member, Self::finish_count, Self::count_failed,
                    );
                    // The count verdict crosses into the full model only
                    // after the visit has released its original workspace.
                    if let ::std::option::Option::Some(source) = failure {
                        return ::std::result::Result::Err(source.map_field(|cause| match cause {
                            #cardinality::Missing => #error::Missing,
                            #cardinality::Excess => #error::Excess,
                        }));
                    }
                    let outcome = outcome.map_err(producer_failure)?;
                    if outcome == ::precision_wire_model::Projection::Stopped { return ::std::result::Result::Ok(outcome); }
                }
                let mut selected = ::std::option::Option::None;
                let mut failure = ::std::option::Option::None;
                let state = #state { context, selected: &mut selected, failure: &mut failure, buffered };
                let outcome = ::precision_wire_model::IndexedMemberPreparation::visit_with_projected_failure(
                    context, capture, object, state, Self::select_member, Self::finish_selection, Self::failed,
                );
                if let ::std::option::Option::Some(source) = failure { return ::std::result::Result::Err(source); }
                let outcome = outcome.map_err(producer_failure)?;
                if outcome == ::precision_wire_model::Projection::Stopped { return ::std::result::Result::Ok(outcome); }
                let selected = selected.ok_or_else(|| ::precision_wire_model::ObjectModelError::Declaration { source: #error::Missing })?;
                ::std::result::Result::Ok(visitor(&selected).into())
            }
        }
        impl #model {
            fn buffered_text_workspace() -> ::std::result::Result<u64, ::precision_wire_model::ProjectionError> {
                type Error = ::precision_wire_model::ObjectModelError<#error>;
                type Reply = ::std::result::Result<::std::ops::ControlFlow<(), u64>, Error>;
                type BufferedReply = ::std::result::Result<::std::ops::ControlFlow<(), u64>, ::precision_wire_model::BufferedModelError<Error>>;
                // The acquired visitor admits the wrapped reply. The original
                // declaration reply is moved when it enters that destination.
                ::precision_wire_model::checked_workspace_size(0, &[
                    ::std::mem::size_of::<::precision_wire_model::BufferedText<'_, '_, '_>>(),
                    ::std::mem::size_of::<Reply>().saturating_sub(::std::mem::size_of::<BufferedReply>()),
                ])
            }

            fn project_direct_text(label: ::precision_wire_model::BufferedText<'_, '_, '_>) -> ::std::result::Result<::std::ops::ControlFlow<(), u64>, ::precision_wire_model::ObjectModelError<#error>> {
                #(#buffered_names)*
                ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #error::Unknown { decoded_bytes: label.utf8_len() } })
            }

            fn project_buffered_text(label: ::precision_wire_model::BufferedText<'_, '_, '_>) -> ::std::result::Result<::std::ops::ControlFlow<(), u64>, ::precision_wire_model::BufferedModelError<::precision_wire_model::ObjectModelError<#error>>> {
                // The acquiring visitor selects this typed reply before releasing the provider.
                Self::project_direct_text(label)
                    .map_err(|source| ::precision_wire_model::BufferedModelError::Domain { source })
            }
        }

        impl ::precision_wire_model::SourceModel for #model {
            type Error = ::precision_wire_model::ObjectModelError<#error>;
            fn classify_source_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { #executor::classify_failure(source) }
            fn visit_source_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #executor::visit_failure_diagnostics(source, visitor) }
            fn with_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::SourceNode<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> { #executor::convert(operation, source, false, visitor) }
        }
        impl ::precision_wire_model::BufferedSourceModel for #model {
            type Error = ::precision_wire_model::ObjectModelError<#error>;
            fn classify_buffered_failure(source: &Self::Error) -> ::precision_wire_model::SourceFailureClass { #executor::classify_failure(source) }
            fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut ::precision_wire_model::SourceDiagnosticVisitor<'_>) -> ::std::result::Result<::std::ops::ControlFlow<()>, ::precision_wire_model::SourceDiagnosticFinalizationError> { #executor::visit_failure_diagnostics(source, visitor) }
            fn with_buffered_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: ::precision_wire_model::BufferedSource<'_>, visitor: &mut ::precision_wire_model::ModelVisitor<'_>) -> ::std::result::Result<::precision_wire_model::Projection, Self::Error> { #executor::convert(operation, source.node(), true, visitor) }
        }
    }
}
