use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

pub(super) fn internal_source_payload(
    error_path: &TokenStream,
    envelope: &Ident,
    model: &impl quote::ToTokens,
    failure: &Ident,
    tag: &str,
    emitted: &impl quote::ToTokens,
) -> TokenStream {
    let resource = super::internal_source_admission::refusal(error_path);
    quote! {
        let retain_failure = |failure: &mut ::std::option::Option<#error_path>, source| {
            if failure.is_none() {
                *failure = match capture.capture() {
                    ::std::result::Result::Ok(true) => ::std::option::Option::Some(source),
                    ::std::result::Result::Ok(false) => ::std::option::Option::None,
                    ::std::result::Result::Err(source) => ::std::option::Option::Some(#error_path::Projection(source)),
                };
            }
            ::std::ops::ControlFlow::Break(())
        };
        let map_failure = |cause| match cause {
            ::precision_wire_model::ModelVisitError::Model(source) => #error_path::#failure { source: ::std::boxed::Box::new(source) },
            ::precision_wire_model::ModelVisitError::Visitor { source } => source,
        };
        let converted = ::precision_wire_model::try_project_local_acquired_model_source::<::precision_wire_model::Buffered<#model>, #error_path>(context, payload, &mut |value| {
            ::precision_wire_model::try_project(value, &mut |node| {
                let ::precision_wire_model::WireNode::Object(object) = node else {
                    return ::std::result::Result::Err(#error_path::NormalizedNotObject);
                };
                let envelope = #envelope::new(context, #tag, #emitted, object).map_err(#resource)?;
                ::std::result::Result::Ok(visitor(&envelope))
            }).map(::std::ops::ControlFlow::from).map_err(|cause| match cause {
                ::precision_wire_model::ProjectionVisitError::Projection { source } => #error_path::Projection(source),
                ::precision_wire_model::ProjectionVisitError::Visitor { source } => source,
            })
        });
        match converted {
            ::std::result::Result::Ok(outcome) => outcome.into(),
            ::std::result::Result::Err(source) => retain_failure(&mut state.failure, map_failure(source)),
        }
    }
}
