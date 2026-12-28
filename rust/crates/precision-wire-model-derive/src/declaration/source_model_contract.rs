use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::Ident;

#[derive(Clone, Copy)]
pub(super) enum SourceModelContract {
    Direct,
    Buffered,
}

impl SourceModelContract {
    pub(super) fn field_model(self, model: TokenStream) -> TokenStream {
        match self {
            Self::Direct => model,
            Self::Buffered => quote! { ::precision_wire_model::Buffered<#model> },
        }
    }
    pub(super) fn model_trait(self) -> TokenStream {
        match self {
            Self::Direct => quote! { ::precision_wire_model::SourceModel },
            Self::Buffered => quote! { ::precision_wire_model::BufferedSourceModel },
        }
    }
    pub(super) fn method(self) -> Ident {
        match self {
            Self::Direct => format_ident!("with_source"),
            Self::Buffered => format_ident!("with_buffered_source"),
        }
    }
    pub(super) fn missing_method(self) -> Ident {
        match self {
            Self::Direct => format_ident!("missing_value"),
            Self::Buffered => format_ident!("missing_buffered_value"),
        }
    }
    pub(super) fn input(self) -> TokenStream {
        match self {
            Self::Direct => quote! { ::precision_wire_model::SourceNode<'_> },
            Self::Buffered => quote! { ::precision_wire_model::BufferedSource<'_> },
        }
    }
    pub(super) fn structure(self) -> TokenStream {
        match self {
            Self::Direct => quote! {},
            Self::Buffered => quote! { let source = source.node(); },
        }
    }
    pub(super) fn view(self, name: &Ident) -> Ident {
        match self {
            Self::Direct => format_ident!("__{}Source", name),
            Self::Buffered => format_ident!("__{}BufferedSource", name),
        }
    }
    pub(super) fn validate_field(model: &TokenStream, occurrence: &TokenStream) -> TokenStream {
        quote! { ::precision_wire_model::project_model_value::<#model, _>(context, &#occurrence, &mut |_| ::std::ops::ControlFlow::Continue(())) }
    }
}
