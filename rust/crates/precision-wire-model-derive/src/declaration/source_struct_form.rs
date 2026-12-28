use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

#[derive(Clone, Copy)]
pub(super) enum SourceStructForm {
    MapOrSequence,
    Object,
}
impl SourceStructForm {
    pub(super) fn sequence_method(
        self,
        validation_state: &Ident,
        positional: &[TokenStream],
        positional_missing: &[TokenStream],
        missing: &[TokenStream],
        count: usize,
        error_name: &TokenStream,
    ) -> TokenStream {
        let element_validation = if positional.is_empty() {
            quote! {
                ::std::result::Result::Err(#error_name::UnexpectedElement { expected_fields: #count, index: state.position })
            }
        } else {
            quote! {
                match state.position {
                    #(#positional)*
                    index => return ::std::result::Result::Err(#error_name::UnexpectedElement { expected_fields: #count, index }),
                }
                state.position += 1;
                ::std::result::Result::Ok(::std::ops::ControlFlow::Continue(()))
            }
        };
        match self {
            Self::Object => TokenStream::new(),
            Self::MapOrSequence => quote! {
                fn validate_element(
                    state: &mut #validation_state<'_, 'source, #error_name>,
                    occurrence: ::precision_wire_model::SourceOccurrence<'source>,
                ) -> ::std::result::Result<::std::ops::ControlFlow<()>, #error_name> {
                    let context = state.context;
                    let occurrences = &mut *state.occurrences;
                    let _ = (context, &*occurrences, occurrence);
                    #element_validation
                }

                fn finish_element(
                    state: &mut #validation_state<'_, 'source, #error_name>,
                ) -> ::std::result::Result<::precision_wire_model::Projection, ::precision_wire_model::ObjectModelError<#error_name>> {
                    let context = state.context;
                    let occurrences = &mut *state.occurrences;
                    let position = state.position;
                    let _ = (context, &*occurrences, position);
                    #(#positional_missing)*
                    #(#missing)*
                    ::std::result::Result::Ok(::precision_wire_model::Projection::Completed)
                }
            },
        }
    }

    pub(super) fn sequence_arm(
        self,
        validation_state: &Ident,
        validation_residency: &TokenStream,
    ) -> TokenStream {
        let checkpoint = super::source_view_admission::source_validation_checkpoint();
        match self {
            Self::Object => TokenStream::new(),
            Self::MapOrSequence => quote! {
                ::precision_wire_model::SourceNode::Sequence(sequence) => {
                    #validation_residency
                    let validation_state = #validation_state { context, occurrences, failure: &mut validation_failure, position: 0 };
                    let outcome = ::precision_wire_model::IndexedElementPreparation::visit_locally(
                        context, capture, sequence, validation_state, Self::validate_element, Self::finish_element, Self::validation_failed,
                        |source| ::precision_wire_model::ObjectModelError::Members(::precision_wire_model::CollectionSourceError::Producer(source)),
                    );
                    if let ::std::option::Option::Some(source) = validation_failure { return ::std::result::Result::Err(source); }
                    let projected = outcome?;
                    #checkpoint
                    ::std::result::Result::Ok(projected)
                }
            },
        }
    }
    pub(super) fn mismatch(self) -> TokenStream {
        match self {
            Self::MapOrSequence => {
                quote! { ::precision_wire_model::SourceShapeError::MismatchChoices { expected:&[::precision_wire_model::SourceShape::Object,::precision_wire_model::SourceShape::Sequence],found:source.shape() } }
            }
            Self::Object => {
                quote! { ::precision_wire_model::SourceShapeError::Mismatch { expected: ::precision_wire_model::SourceShape::Object,found:source.shape() } }
            }
        }
    }
}
