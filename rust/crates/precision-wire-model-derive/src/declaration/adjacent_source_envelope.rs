use proc_macro2::TokenStream;
use quote::quote;
use syn::Ident;
pub(super) fn adjacent_source_envelope(envelope: &Ident) -> TokenStream {
    quote! {
        #[derive(::std::fmt::Debug, ::bon::Builder)]
        struct #envelope<'value> {
            tag: &'static str,
            content: &'static str,
            name: &'static str,
            value: ::std::option::Option<&'value dyn ::precision_wire_model::WireValue>,
        }
        impl ::precision_wire_model::WireValue for #envelope<'_> {
            fn visit_root(&self, visitor: &mut ::precision_wire_model::NodeVisitor<'_>) -> ::std::ops::ControlFlow<()> { visitor(::precision_wire_model::WireNode::Object(self)) }
        }
        impl ::precision_wire_model::WireObject for #envelope<'_> {
            fn visit_members(&self, visitor: &mut ::precision_wire_model::MemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                visitor(::precision_wire_model::WireText::Utf8(self.tag), ::precision_wire_model::WireNode::Text(::precision_wire_model::WireText::Utf8(self.name)))?;
                if let ::std::option::Option::Some(value) = self.value { ::precision_wire_model::visit_child(value, &mut |node| visitor(::precision_wire_model::WireText::Utf8(self.content), node))?; }
                ::std::ops::ControlFlow::Continue(())
            }
            fn visit_represented_members(&self, visitor: &mut ::precision_wire_model::RepresentedMemberVisitor<'_>) -> ::std::ops::ControlFlow<()> {
                let tag = ::precision_wire_model::WireNode::Text(::precision_wire_model::WireText::Utf8(self.name));
                visitor(::precision_wire_model::WireText::Utf8(self.tag), &tag)?;
                if let ::std::option::Option::Some(value) = self.value { visitor(::precision_wire_model::WireText::Utf8(self.content), value)?; }
                ::std::ops::ControlFlow::Continue(())
            }
        }
    }
}
