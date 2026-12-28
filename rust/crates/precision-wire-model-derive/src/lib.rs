//! Immutable wire traversal generated from the declaring model.

#![forbid(unsafe_code)]

mod declaration;

use proc_macro::TokenStream;

/// Derives immutable traversal and the borrowed view named by `wire(view = ViewName)`.
/// `wire(source = SourceName)` generates the private named-field source of the explicit Serde `try_from` conversion.
///
/// An internally tagged newtype flattens the child's members, so the child needs object capability.
/// A mixed externally tagged enum is value-only.
///
/// ```compile_fail,E0277
/// use precision_wire_model_derive::WireModel;
///
/// #[derive(Debug, serde::Serialize, WireModel)]
/// #[wire(view = MixedView)]
/// enum Mixed {
///     Unit,
///     Newtype(u8),
/// }
///
/// #[derive(Debug, serde::Serialize, WireModel)]
/// #[serde(tag = "kind")]
/// #[wire(view = OuterView)]
/// enum Outer {
///     Mixed(Mixed),
/// }
/// ```
///
/// A struct payload supplies the required object capability.
///
/// ```
/// use precision_wire_model::{WireObject, WireValue};
/// use precision_wire_model_derive::WireModel;
///
/// #[derive(Debug, serde::Serialize, WireModel)]
/// #[wire(view = PayloadView)]
/// struct Payload { value: u8 }
///
/// #[derive(Debug, serde::Serialize, WireModel)]
/// #[serde(tag = "kind")]
/// #[wire(view = TaggedView)]
/// enum Tagged { Payload(Payload) }
///
/// fn require_object<T: WireObject>() {}
/// require_object::<Tagged>();
/// let value = Tagged::Payload(Payload { value: 7 });
/// let mut members = 0;
/// assert!(value.visit_root(&mut |node| {
///     let precision_wire_model::WireNode::Object(object) = node else { panic!("object capability") };
///     object.visit_members(&mut |_, _| { members += 1; std::ops::ControlFlow::Continue(()) })
/// }).is_continue());
/// assert_eq!(members, 2);
/// ```
///
/// A generic internally tagged newtype is an object only when its parameter is.
///
/// ```compile_fail,E0277
/// use precision_wire_model::WireObject;
/// use precision_wire_model_derive::WireModel;
///
/// #[derive(Debug, serde::Serialize, WireModel)]
/// #[serde(tag = "kind")]
/// #[wire(view = GenericView)]
/// enum Generic<T> { Child(T) }
///
/// fn require_object<T: WireObject>() {}
/// require_object::<Generic<u8>>();
/// ```
#[proc_macro_derive(WireModel, attributes(serde, wire))]
pub fn derive_wire_model(input: TokenStream) -> TokenStream {
    let declaration = syn::parse_macro_input!(input as syn::DeriveInput);
    declaration::expand(&declaration)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Derives borrowed source validation from the Deserialize-side declaration.
/// Unsupported representations and conversion hooks fail explicit capability coverage.
/// `constructed, borrowed` preserves explicit construction with borrowed struct or internal-enum projection.
/// A field's `wire_source(model = Type)` selects its validation and construction model.
///
/// Internal newtype source flattening requires the child's real object capability.
///
/// ```compile_fail,E0277
/// use precision_wire_model::{BufferedSource, BufferedSourceModel, ModelProjectionError, ModelVisitor, Projection, WireObject};
/// use precision_wire_model_derive::{WireModel, WireSource};
///
/// #[derive(Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, WireModel)]
/// #[wire(view = MixedView)]
/// enum Mixed { Unit, Value { value: u8 } }
/// impl BufferedSourceModel for Mixed {
///     type Error = std::convert::Infallible;
///     fn visit_buffered_failure_diagnostics(source: &mut Self::Error, _: &mut precision_wire_model::SourceDiagnosticVisitor<'_>) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
///         match *source {}
///     }
///     fn with_buffered_source(_: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, _: BufferedSource<'_>, visitor: &mut ModelVisitor<'_>) -> Result<Projection, Self::Error> {
///         Ok(visitor(&Self::Unit).into())
///     }
/// }
/// #[derive(Debug, serde::Serialize, WireModel)]
/// #[serde(transparent)]
/// #[wire(view = WrapperView)]
/// struct Wrapper<T: Ord>(T);
/// impl<T: Ord + WireObject> WireObject for Wrapper<T> {
///     fn visit_members(&self, visitor: &mut precision_wire_model::MemberVisitor<'_>) -> std::ops::ControlFlow<()> {
///         self.0.visit_members(visitor)
///     }
/// }
/// impl<T: Ord + BufferedSourceModel> BufferedSourceModel for Wrapper<T> {
///     type Error = ModelProjectionError<T::Error>;
///     fn visit_buffered_failure_diagnostics(source: &mut Self::Error, visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
///         source.visit_diagnostics(T::visit_buffered_failure_diagnostics, visitor)
///     }
///     fn with_buffered_source(operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>, source: BufferedSource<'_>, visitor: &mut ModelVisitor<'_>) -> Result<Projection, Self::Error> {
///         let std::ops::ControlFlow::Continue(bootstrap) = precision_wire_model::prepare_buffered_model::<T>(operation.context())? else {
///             return Ok(Projection::Stopped);
///         };
///         precision_wire_model::project_buffered_model_source::<T>(bootstrap, source, visitor)
///     }
/// }
/// #[derive(WireSource)]
/// #[serde(tag = "kind")]
/// #[wire_source(error = OuterSourceError)]
/// enum Outer { Value(Wrapper<Mixed>) }
/// ```
#[proc_macro_derive(WireSource, attributes(serde, wire_source, wire))]
pub fn derive_wire_source(input: TokenStream) -> TokenStream {
    let declaration = syn::parse_macro_input!(input as syn::DeriveInput);
    declaration::expand_source(&declaration)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
