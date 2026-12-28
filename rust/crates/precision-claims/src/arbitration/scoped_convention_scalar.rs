use super::scoped_convention_support::ScopedConventionSupport;
use super::scoped_scalar::ScopedScalar;
use crate::ConventionAssertion;

/// Convention scalar with its original opaque support owners.
pub(super) type ScopedConventionScalar<'claims, 'memory, 'resources, A> = ScopedScalar<
    'claims,
    'memory,
    'resources,
    A,
    ConventionAssertion,
    ScopedConventionSupport<'memory, 'resources, A>,
>;
