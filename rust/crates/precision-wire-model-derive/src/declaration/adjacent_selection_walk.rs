use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::Ident;

/// The declarations of the adjacent selection: the operation a payload is consumed under, and the selection
/// that carries the chosen tag ordinal with its payload occurrence.
pub(super) fn selection_declarations(operation: &Ident, selection: &Ident) -> TokenStream {
    let state = format_ident!("{}State", selection);
    quote! {
        #[derive(::std::clone::Clone, ::std::marker::Copy)]
        enum #operation { Direct, Inherited, Owned }
        struct #selection<'source> {
            index: usize,
            payload: ::std::option::Option<(::precision_wire_model::SourceOccurrence<'source>, #operation)>,
        }
        struct #state<'state, 'source, 'account, Failure: ::std::error::Error + 'static> {
            context: &'state ::precision_wire_model::SourceContext<'account>,
            selected: &'state mut ::std::option::Option<usize>,
            payload: &'state mut ::std::option::Option<(::precision_wire_model::SourceOccurrence<'source>, #operation)>,
            failure: &'state mut ::std::option::Option<::precision_wire_model::ObjectModelError<Failure>>,
            capture: &'state ::precision_wire_model::TypedFailureCapture,
            initial: #operation,
            buffered: bool,
            position: usize,
        }
    }
}

/// The selection walk over an adjacent envelope, shared by every consumer of the declaration.
///
/// The tag and the content are selected in either order, and the payload occurrence is kept with the operation
/// it is consumed under: a content seen before its tag is acquired first, so it is consumed owned. The walk
/// returns `None` when the producer stopped; a consumer projects or constructs the selected payload once,
/// after the walk has completed.
#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn selection_walk(
    error_path: &TokenStream,
    operation: &Ident,
    selection: &Ident,
    tag: &str,
    content: &str,
    unknown: &TokenStream,
) -> TokenStream {
    let state = format_ident!("{}State", selection);
    quote! {
        fn selection_bytes() -> ::std::result::Result<u64, ::precision_wire_model::ProjectionError> {
            type SelectionOutcome<'source, Failure> = ::std::result::Result<::std::ops::ControlFlow<(), #selection<'source>>, Failure>;
            type Owned<'source, 'account> = ::precision_wire_model::OwnedSource<'source, 'account>;
            let owned_reply = ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), Owned<'_, '_>>, ::precision_wire_model::ProjectionError>>();
            let acquired = ::std::mem::size_of::<Owned<'_, '_>>()
                + ::std::mem::size_of::<::precision_wire_model::OwnedAcquisitionResult<'_>>();
            // The owned constructor and acquisition admit their internal receipts.
            // The walk holds the constructor reply, then the owner and its checked outcome.
            let owned = owned_reply.max(acquired);
            let walk = ::precision_wire_model::checked_workspace_size(0, &[
                ::std::mem::size_of::<::std::option::Option<usize>>(),
                ::std::mem::size_of::<::std::option::Option<(::precision_wire_model::SourceOccurrence<'_>, #operation)>>(),
                ::std::mem::size_of::<::std::option::Option<::precision_wire_model::ObjectModelError<#error_path>>>(),
                // The state moves into the visitor. The visitor borrows it locally
                // or admits its own preparation and reply on the fallback.
                ::std::mem::size_of::<#state<'_, '_, '_, #error_path>>(),
                ::std::mem::size_of::<SelectionOutcome<'_, #error_path>>(),
                ::std::mem::size_of::<::precision_wire_model::ModelOperation<'_, '_, '_, #error_path>>(),
                ::std::mem::size_of::<::std::option::Option<(&::precision_wire_model::SourceContext<'_>, ::precision_wire_model::SourceNode<'_>, bool)>>(),
                ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_path>>>(),
                owned,
                ::std::mem::size_of::<&::precision_wire_model::SourceOccurrence<'_>>(),
            ])?;
            // The source walk finishes before the continuation moves its selected result.
            let transfer = ::std::mem::size_of::<::std::option::Option<SelectionOutcome<'_, #error_path>>>()
                .max(::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::std::ops::ControlFlow<(), #selection<'_>>>, #error_path>>());
            ::precision_wire_model::checked_workspace_size(walk.max(transfer as u64), &[
                ::std::mem::size_of::<::std::option::Option<::precision_wire_model::TypedFailureCapture>>(),
            ])
        }

        fn indexed_failure(cause: ::precision_wire_model::ObjectModelError<#error_path>) -> #error_path {
            match cause {
                ::precision_wire_model::ObjectModelError::Scratch(source) => #error_path::Projection(source.into()),
                ::precision_wire_model::ObjectModelError::Projection(source) => #error_path::Projection(source),
                ::precision_wire_model::ObjectModelError::UnreportedTypedFailure => #error_path::UnreportedTypedFailure,
                ::precision_wire_model::ObjectModelError::Shape(source) => #error_path::Shape(source),
                ::precision_wire_model::ObjectModelError::Declaration { source } => source,
                ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Element { source, .. }) => source,
                ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Projection { source, .. } | ::precision_wire_model::CollectionSourceError::Producer(source)) => #error_path::Projection(source),
            }
        }

        fn select_member<'source>(state: &mut #state<'_, 'source, '_, #error_path>, label: ::precision_wire_model::WireText<'_>, occurrence: ::precision_wire_model::SourceOccurrence<'source>) -> ::std::result::Result<::std::ops::ControlFlow<()>, #error_path> {
            let context = state.context;
            let selected = &mut *state.selected;
            let payload = &mut *state.payload;
            let buffered = state.buffered;
            let initial = state.initial;
            let capture = state.capture;
            let failure = &mut *state.failure;
            let is_tag = match label.try_equals_in(#tag, context).map_err(#error_path::Projection)? {
                ::std::ops::ControlFlow::Continue(matched) => matched,
                ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
            };
            if is_tag {
                if selected.is_some() { return ::std::result::Result::Err(#error_path::DuplicateTag); }
                let ::std::option::Option::Some(index) = Self::tag(context, occurrence, buffered)? else { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); };
                *selected = ::std::option::Option::Some(index);
            } else if match label.try_equals_in(#content, context).map_err(#error_path::Projection)? {
                ::std::ops::ControlFlow::Continue(matched) => matched,
                ::std::ops::ControlFlow::Break(()) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
            } {
                if payload.is_some() { return ::std::result::Result::Err(#error_path::DuplicateContent); }
                if selected.is_some() {
                    *payload = ::std::option::Option::Some((occurrence, initial));
                } else {
                    let acquired = ::precision_wire_model::OwnedSource::check_acquisition_in(context, &occurrence)
                        .map_err(#error_path::Projection)?;
                    match acquired {
                        ::std::result::Result::Ok(::precision_wire_model::Projection::Completed) => {},
                        ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                        ::std::result::Result::Err(source) => {
                            *failure = match capture.capture() {
                                ::std::result::Result::Ok(true) => ::std::option::Option::Some(::precision_wire_model::ObjectModelError::Declaration { source: #error_path::Acquisition(source) }),
                                ::std::result::Result::Ok(false) => ::std::option::Option::None,
                                ::std::result::Result::Err(source) => ::std::option::Option::Some(::precision_wire_model::ObjectModelError::Projection(source)),
                            };
                            return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
                        }
                    }
                    if ::precision_wire_model::projection_checkpoint().map_err(#error_path::Projection)?.is_break() { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
                    *payload = ::std::option::Option::Some((occurrence, #operation::Owned));
                }
            } else { #unknown }
            ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()))
        }

        fn select_element<'source>(state: &mut #state<'_, 'source, '_, #error_path>, occurrence: ::precision_wire_model::SourceOccurrence<'source>) -> ::std::result::Result<::std::ops::ControlFlow<()>, #error_path> {
            let flow = match state.position {
                0 => {
                    *state.selected = Self::tag(state.context, occurrence, state.buffered)?;
                    if state.selected.is_some() { ::std::ops::ControlFlow::Continue(()) } else { ::std::ops::ControlFlow::Break(()) }
                }
                1 => {
                    if state.selected.is_none() { return ::std::result::Result::Err(#error_path::MissingTag); }
                    *state.payload = ::std::option::Option::Some((occurrence, state.initial));
                    ::std::ops::ControlFlow::Continue(())
                }
                index => return ::std::result::Result::Err(#error_path::SequenceLength { expected: Self::SEQUENCE_FIELDS, actual: index + 1 }),
            };
            state.position += 1;
            ::std::result::Result::Ok(flow)
        }

        fn finish_members(_: &mut #state<'_, '_, '_, #error_path>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_path>> {
            ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)
        }

        fn finish_elements(state: &mut #state<'_, '_, '_, #error_path>) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_path>> {
            if state.position != Self::SEQUENCE_FIELDS {
                return ::std::result::Result::Err(::precision_wire_model::ObjectModelError::Declaration { source: #error_path::SequenceLength { expected: Self::SEQUENCE_FIELDS, actual: state.position } });
            }
            ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)
        }

        fn selection_failed(state: &mut #state<'_, '_, '_, #error_path>, source: ::precision_wire_model::ObjectModelError<#error_path>) {
            *state.failure = ::std::option::Option::Some(source);
        }

        fn select<'source>(context: &::precision_wire_model::SourceContext<'_>, source: ::precision_wire_model::SourceNode<'source>, buffered: bool) -> ::std::result::Result<::std::option::Option<#selection<'source>>, #error_path> {
            // The converters admit the selected occurrence through its handoff. Retire the walk
            // and its producer preparation before either converter starts consuming that occurrence.
            let bytes = Self::selection_bytes().map_err(#error_path::Projection)?;
            let outcome = ::precision_wire_model::ModelOperation::raw(context).with_local_construction(
                bytes,
                move |capture| Self::select_captured(context, source, buffered, capture),
                #error_path::Projection,
                || #error_path::UnreportedTypedFailure,
            )?;
            ::std::result::Result::Ok(outcome.continue_value())
        }

        fn select_captured<'source>(context: &::precision_wire_model::SourceContext<'_>, source: ::precision_wire_model::SourceNode<'source>, buffered: bool, capture: &::precision_wire_model::TypedFailureCapture) -> ::std::result::Result<::std::ops::ControlFlow<(), #selection<'source>>, #error_path> {
            if ::precision_wire_model::projection_checkpoint().map_err(#error_path::Projection)?.is_break() {
                return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()));
            }
            let initial = if buffered { #operation::Inherited } else { #operation::Direct };
            let mut selected = ::std::option::Option::None;
            let mut payload = ::std::option::Option::None;
            let mut failure = ::std::option::Option::None;
            let outcome = match source {
                ::precision_wire_model::SourceNode::Object(object) => {
                    let state = #state { context, selected: &mut selected, payload: &mut payload, failure: &mut failure, capture, initial, buffered, position: 0 };
                    let outcome = ::precision_wire_model::IndexedMemberPreparation::visit_locally(
                        context, capture, object, state, Self::select_member, Self::finish_members,
                        Self::selection_failed, ::precision_wire_model::ObjectModelError::Projection,
                    );
                    if let ::std::option::Option::Some(cause) = failure { return ::std::result::Result::Err(Self::indexed_failure(cause)); }
                    outcome.map_err(Self::indexed_failure)?
                }
                ::precision_wire_model::SourceNode::Sequence(sequence) => {
                    let state = #state { context, selected: &mut selected, payload: &mut payload, failure: &mut failure, capture, initial, buffered, position: 0 };
                    let outcome = ::precision_wire_model::IndexedElementPreparation::visit_locally(
                        context, capture, sequence, state, Self::select_element, Self::finish_elements,
                        Self::selection_failed, ::precision_wire_model::ObjectModelError::Projection,
                    );
                    if let ::std::option::Option::Some(cause) = failure { return ::std::result::Result::Err(Self::indexed_failure(cause)); }
                    outcome.map_err(Self::indexed_failure)?
                }
                _ => return ::std::result::Result::Err(#error_path::Shape(::precision_wire_model::SourceShapeError::MismatchChoices { expected: &[::precision_wire_model::SourceShape::Object, ::precision_wire_model::SourceShape::Sequence], found: source.shape() })),
            };
            if outcome == ::precision_wire_model::Projection::Stopped { return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())); }
            let index = selected.ok_or(#error_path::MissingTag)?;
            ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(#selection { index, payload }))
        }
    }
}
