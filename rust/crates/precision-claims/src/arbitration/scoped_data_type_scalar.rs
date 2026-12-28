use super::scoped_data_type_support::ScopedDataTypeSupport;
use super::scoped_scalar::ScopedScalar;
use crate::DataTypeAssertion;

/// Data type scalar with its original variable-payload owners.
pub(super) type ScopedDataTypeScalar<'claims, 'memory, 'resources, A> = ScopedScalar<
    'claims,
    'memory,
    'resources,
    A,
    DataTypeAssertion,
    ScopedDataTypeSupport<'memory, 'resources, A>,
>;
