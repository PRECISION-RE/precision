use proc_macro2::TokenStream;
use quote::quote;
use syn::{Ident, Visibility};

use super::source_model_contract::SourceModelContract;

pub(super) fn identifier_error(name: &Ident, visibility: &Visibility) -> TokenStream {
    quote! {
        #[doc = "Declared internal variant identifier conversion failure."]
        #[derive(::std::fmt::Debug, ::thiserror::Error)]
        #visibility enum #name {
            #[doc = "Unknown decoded variant spelling."]
            #[error("unknown internal variant has {decoded_bytes} decoded UTF-8 bytes")]
            Unknown { #[doc = "Complete decoded measure without ownership."] decoded_bytes: usize },
            #[doc = "Unsigned ordinal is outside the deserializable variant set."]
            #[error("unknown internal variant ordinal {ordinal} for {variants} variants")]
            Ordinal { #[doc = "Original unsigned ordinal."] ordinal: u64, #[doc = "Number of participating variants."] variants: usize },
            #[doc = "Identifier has an unsupported structural kind."]
            #[error("invalid internal variant identifier shape")]
            Shape(#[source] ::precision_wire_model::SourceShapeError),
            #[doc = "Original unsigned identifier conversion failure."]
            #[error("invalid internal variant ordinal")]
            Integer(#[source] ::precision_wire_model::ScalarSourceError),
            #[doc = "Identifier traversal stopped before delivering a value."]
            #[error("internal variant identifier traversal stopped")]
            Stopped,
            #[doc = "Identifier producer violated the checked delivery protocol."]
            #[error("invalid internal variant identifier producer")]
            Projection(#[source] ::precision_wire_model::ProjectionError),
        }
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one quoted expansion, which reads as the code it generates"
)]
pub(super) fn decode_identifier(
    error: &Ident,
    names: &[TokenStream],
    ordinals: &[TokenStream],
    count: usize,
    contract: SourceModelContract,
) -> TokenStream {
    let numeric = match contract {
        SourceModelContract::Direct => quote! {},
        SourceModelContract::Buffered => quote! {
            ::precision_wire_model::SourceNode::Number(_) | ::precision_wire_model::SourceNode::NumberView(_) => {
                let operation = ::precision_wire_model::ModelOperation::raw(context);
                match <u64 as ::precision_wire_model::SourceConstruction>::construct_direct(&operation, node) {
                    ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(ordinal)) => match ordinal {
                        #(#ordinals)*
                        ordinal => ::std::result::Result::Err(#error::Ordinal { ordinal, variants: #count }),
                    },
                    ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::ops::ControlFlow::Break(()),
                    ::std::result::Result::Err(source) => ::std::result::Result::Err(#error::Integer(source)),
                }
            }
        },
    };
    quote! {
        fn decode_retaining(state: &mut (&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture, &mut ::std::option::Option<#error>), value: &dyn ::precision_wire_model::SourceValue) -> ::std::result::Result<::std::ops::ControlFlow<(), usize>, #error> {
            let mut decoder = (state.0, state.1);
            match Self::decode_identifier(&mut decoder, value) {
                ::std::result::Result::Err(source) => {
                    *state.2 = ::std::option::Option::Some(source);
                    ::std::result::Result::Ok(::std::ops::ControlFlow::Break(()))
                }
                result => result,
            }
        }
        fn decode_identifier(state: &mut (&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture), value: &dyn ::precision_wire_model::SourceValue) -> ::std::result::Result<::std::ops::ControlFlow<(), usize>, #error> {
            let (context, capture) = *state;
            match ::precision_wire_model::projection_checkpoint() {
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) => {},
                ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source)),
            }
            fn select_failure<Grant>(selection: &mut (::std::option::Option<::std::result::Result<usize, #error>>, Grant), capture: &::precision_wire_model::TypedFailureCapture, error: #error) -> ::std::ops::ControlFlow<()> {
                    selection.0 = match capture.capture() {
                        ::std::result::Result::Ok(true) => ::std::option::Option::Some(::std::result::Result::Err(error)),
                        ::std::result::Result::Ok(false) => ::std::option::Option::None,
                        ::std::result::Result::Err(source) => ::std::option::Option::Some(::std::result::Result::Err(#error::Projection(source))),
                    };
                    ::std::ops::ControlFlow::Break(())
            }
            fn construct_callback<'call, 'account: 'call, Grant: 'call>(
                (context, capture, selection): (
                    &'call ::precision_wire_model::SourceContext<'account>,
                    &'call ::precision_wire_model::TypedFailureCapture,
                    &'call mut (::std::option::Option<::std::result::Result<usize, #error>>, Grant),
                ),
            ) -> impl FnMut(::precision_wire_model::SourceNode<'_>) -> ::std::ops::ControlFlow<()> + 'call {
                move |node| {
                    let selected = match node {
                        ::precision_wire_model::SourceNode::Text(label) => {
                            #(#names)*
                            ::std::result::Result::Err(#error::Unknown { decoded_bytes: label.utf8_len() })
                        }
                        #numeric
                        source => ::std::result::Result::Err(#error::Shape(::precision_wire_model::SourceShapeError::Mismatch {
                            expected: ::precision_wire_model::SourceShape::Text, found: source.shape(),
                        })),
                    };
                    match selected {
                        ::std::result::Result::Ok(index) => {
                            selection.0 = ::std::option::Option::Some(::std::result::Result::Ok(index));
                            ::std::ops::ControlFlow::Continue(())
                        }
                        ::std::result::Result::Err(error) => select_failure(selection, capture, error),
                    }
                }
            }
            fn callback_bytes<Grant, State, Callback, Constructor>(_: Constructor) -> ::std::result::Result<(u64, u64), ::precision_wire_model::ProjectionError>
            where Constructor: FnOnce(State) -> Callback {
                let construction = ::precision_wire_model::checked_workspace_size(0, &[
                        ::std::mem::size_of::<State>(),
                        ::std::mem::size_of::<State>(),
                        ::std::mem::size_of::<Constructor>(),
                        ::std::mem::size_of::<fn(State) -> Callback>(),
                        ::std::mem::size_of::<Callback>(),
                        ::std::mem::size_of::<::std::result::Result<u64, ::precision_wire_model::ProjectionError>>(),
                        ::std::mem::size_of::<::std::result::Result<::precision_wire_model::ScratchGrant<'_>, ::precision_wire_model::ScratchRefusal>>(),
                        ::std::mem::size_of::<::std::result::Result<::precision_wire_model::ScratchGrant<'_>, ::precision_wire_model::ScratchRefusal>>(),
                    ])?;
                let resident = ::precision_wire_model::checked_workspace_size(0, &[
                    ::std::mem::size_of::<(::std::option::Option<::std::result::Result<usize, #error>>, Grant)>(),
                    ::std::mem::size_of::<Callback>(),
                    ::std::mem::size_of::<::precision_wire_model::SourceNode<'_>>(),
                    ::std::mem::size_of::<::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ProjectionError>>(),
                    ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), usize>, #error>>(),
                ])?;
                ::std::result::Result::Ok((construction, resident))
            }
            fn failure(capture: &::precision_wire_model::TypedFailureCapture, error: #error) -> ::std::result::Result<::std::ops::ControlFlow<(), usize>, #error> {
                match capture.capture() {
                    ::std::result::Result::Ok(true) => ::std::result::Result::Err(error),
                    ::std::result::Result::Ok(false) => ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                    ::std::result::Result::Err(source) => ::std::result::Result::Err(#error::Projection(source)),
                }
            }
            fn finish(
                capture: &::precision_wire_model::TypedFailureCapture,
                selection: ::std::option::Option<::std::result::Result<usize, #error>>,
                projected: ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ProjectionError>,
            ) -> ::std::result::Result<::std::ops::ControlFlow<(), usize>, #error> {
                match (selection, projected) {
                    (::std::option::Option::Some(::std::result::Result::Err(source)), _) => ::std::result::Result::Err(source),
                    (_, ::std::result::Result::Err(source)) => failure(capture, #error::Projection(source)),
                    (_, ::std::result::Result::Ok(::precision_wire_model::Projection::Stopped)) => ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                    (::std::option::Option::Some(::std::result::Result::Ok(index)), ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)) => ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(index)),
                    (::std::option::Option::None, ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)) => failure(capture, #error::Stopped),
                }
            }
            match context.local_source_checkpoint() {
                ::std::result::Result::Ok(::std::option::Option::Some(::std::ops::ControlFlow::Continue(()))) => {
                    let (_, resident) = callback_bytes::<(), _, _, _>(construct_callback::<()>).map_err(#error::Projection)?;
                    let bytes = ::precision_wire_model::checked_workspace_size(resident, &[
                        ::std::mem::size_of::<(&::precision_wire_model::SourceContext<'_>, &::precision_wire_model::TypedFailureCapture, &mut (::std::option::Option<::std::result::Result<usize, #error>>, ()))>(),
                        ::std::mem::size_of::<::std::result::Result<::std::option::Option<::precision_wire_model::Projection>, ::precision_wire_model::ProjectionError>>(),
                        ::std::mem::size_of::<::std::result::Result<::std::ops::ControlFlow<(), ::std::ops::ControlFlow<(), usize>>, #error>>(),
                    ]).map_err(#error::Projection)?;
                    let outcome = context.with_local_scratch(bytes, || {
                        let mut selection = (::std::option::Option::None, ());
                        let projected = {
                            let mut callback = construct_callback((context, capture, &mut selection));
                            ::precision_wire_model::try_project_local_source(context, value, &mut callback)
                                .and_then(|projection| projection.ok_or(::precision_wire_model::ProjectionError::MissingScratchCheckpoint))
                        };
                        finish(capture, selection.0, projected)
                    }, #error::Projection)?;
                    return ::std::result::Result::Ok(outcome.continue_value().unwrap_or(::std::ops::ControlFlow::Break(())));
                }
                ::std::result::Result::Ok(::std::option::Option::Some(::std::ops::ControlFlow::Break(()))) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                ::std::result::Result::Ok(::std::option::Option::None) => {}
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source)),
            }
            let (construction_bytes, resident_bytes) = match callback_bytes::<::precision_wire_model::ScratchGrant<'_>, _, _, _>(construct_callback::<::precision_wire_model::ScratchGrant<'_>>) {
                ::std::result::Result::Ok(bytes) => bytes,
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source)),
            };
            let construction = match context.reserve(1, construction_bytes) {
                ::std::result::Result::Ok(grant) => grant,
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source.into())),
            };
            match ::precision_wire_model::projection_checkpoint() {
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) => {},
                ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source)),
            }
            let residency = context.reserve(1, resident_bytes);
            match ::precision_wire_model::projection_checkpoint() {
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) => {},
                ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source)),
            }
            let residency = match residency {
                ::std::result::Result::Ok(grant) => grant,
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source.into())),
            };
            let mut selection = (::std::option::Option::None, residency);
            let factory_bytes = match ::precision_wire_model::SourceProjectionBootstrap::<dyn ::precision_wire_model::SourceValue + '_>::factory_bytes() {
                ::std::result::Result::Ok(bytes) => bytes,
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source)),
            };
            let factory_frame = match context.reserve(1, factory_bytes) {
                ::std::result::Result::Ok(grant) => grant,
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source.into())),
            };
            match ::precision_wire_model::projection_checkpoint() {
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) => {},
                ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source)),
            }
            let bootstrap = match ::precision_wire_model::SourceProjectionBootstrap::new(context) {
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(bootstrap)) => bootstrap,
                ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source)),
            };
            drop(factory_frame);
            match ::precision_wire_model::projection_checkpoint() {
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) => {},
                ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source)),
            }
            let constructor: fn(_) -> _ = construct_callback;
            let mut callback = constructor((context, capture, &mut selection));
            drop(construction);
            match ::precision_wire_model::projection_checkpoint() {
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) => {},
                ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => return ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                ::std::result::Result::Err(source) => return failure(capture, #error::Projection(source)),
            }
            let outcome = ::precision_wire_model::project_source_in(bootstrap, value, &mut callback);
            drop(callback);
            let result = finish(capture, selection.0.take(), outcome);
            drop(selection);
            let checkpoint = ::precision_wire_model::projection_checkpoint();
            match result {
                ::std::result::Result::Err(source) => ::std::result::Result::Err(source),
                ::std::result::Result::Ok(flow) => match checkpoint {
                    ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(())) => ::std::result::Result::Ok(flow),
                    ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())) => ::std::result::Result::Ok(::std::ops::ControlFlow::Break(())),
                    ::std::result::Result::Err(source) => failure(capture, #error::Projection(source)),
                },
            }
        }
    }
}
