use super::scoped_convention_support::ScopedConventionSupport;
use super::scoped_scalar_value::ScopedScalarValue;

/// Convention support state with its original opaque owners.
pub(super) type ScopedConventionScalarValue<'memory, 'resources, A> =
    ScopedScalarValue<ScopedConventionSupport<'memory, 'resources, A>>;
