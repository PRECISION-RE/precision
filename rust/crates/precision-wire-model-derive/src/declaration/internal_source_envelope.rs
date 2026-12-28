use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;

pub(super) fn internal_source_envelope(envelope: &Ident, empty: &Ident) -> TokenStream {
    quote! {
        #[derive(::std::fmt::Debug)]
        struct #empty;
        impl ::precision_wire_model::WireObject for #empty {
            fn visit_members(&self, _: &mut ::precision_wire_model::MemberVisitor<'_>) -> ::std::ops::ControlFlow<()> { ::std::ops::ControlFlow::Continue(()) }
        }
        impl ::precision_wire_model::WireValue for #empty {
            fn visit_root(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> { visitor(::precision_wire_model::WireNode::Object(self)) }
        }
        #[derive(::std::fmt::Debug, ::bon::Builder)]
        #[builder(start_fn(vis = ""), builder_type(vis = ""))]
        struct #envelope<'value, 'account> {
            tag: &'static str,
            name: &'static str,
            value: &'value dyn ::precision_wire_model::WireObject,
            #[builder(name = residency)]
            _residency: ::precision_wire_model::ScratchGrant<'account>,
        }
        impl<'value, 'account> #envelope<'value, 'account> {
            fn new(context: &::precision_wire_model::SourceContext<'account>, tag: &'static str, name: &'static str, value: &'value dyn ::precision_wire_model::WireObject) -> ::std::result::Result<Self, ::precision_wire_model::ScratchRefusal> {
                let residency = context.reserve(1, ::std::mem::size_of::<Self>() as u64)?;
                ::std::result::Result::Ok(Self::builder().tag(tag).name(name).value(value).residency(residency).build())
            }
        }
        impl ::precision_wire_model::WireValue for #envelope<'_, '_> {
            fn visit_root(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> { visitor(::precision_wire_model::WireNode::Object(self)) }
        }
        impl ::precision_wire_model::WireObject for #envelope<'_, '_> {
            fn visit_members(&self, visitor: &mut ::precision_wire_model::MemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                visitor(::precision_wire_model::WireText::Utf8(self.tag), ::precision_wire_model::WireNode::Text(::precision_wire_model::WireText::Utf8(self.name)))?;
                self.value.visit_members(visitor)
            }
            fn visit_represented_members(&self, visitor: &mut ::precision_wire_model::RepresentedMemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                let tag = ::precision_wire_model::WireNode::Text(::precision_wire_model::WireText::Utf8(self.name));
                visitor(::precision_wire_model::WireText::Utf8(self.tag), &tag)?;
                self.value.visit_represented_members(visitor)
            }
        }
    }
}
