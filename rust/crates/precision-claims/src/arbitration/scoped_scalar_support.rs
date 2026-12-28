use std::cmp::Ordering;

use precision_resource_bounds::ResourceAdmission;

use super::checked_value_contest::CheckedValueContest;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_convention_support::ScopedConventionSupport;
use super::scoped_data_type_support::ScopedDataTypeSupport;
use crate::{ConventionAssertion, DataTypeAssertion};

/// Closed assertion owners accepted by scoped scalar arbitration.
pub(super) trait ScopedScalarSupport<'memory, 'resources, A: ResourceAdmission + ?Sized, T>:
    precision_wire_model::WireValue + Sized
{
    fn compare<E>(
        left: &T,
        right: &T,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Ordering, E>;

    fn from_contenders<E>(
        contest: &CheckedValueContest<'_, 'memory, 'resources, A, T>,
        contenders: &[usize],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static;
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedScalarSupport<'memory, 'resources, A, ConventionAssertion>
    for ScopedConventionSupport<'memory, 'resources, A>
{
    fn compare<E>(
        left: &ConventionAssertion,
        right: &ConventionAssertion,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Ordering, E> {
        left.compare_checked(right, &mut || checkpoint())
    }

    fn from_contenders<E>(
        contest: &CheckedValueContest<'_, 'memory, 'resources, A, ConventionAssertion>,
        contenders: &[usize],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        Self::from_contenders(contest, contenders, checkpoint)
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedScalarSupport<'memory, 'resources, A, DataTypeAssertion>
    for ScopedDataTypeSupport<'memory, 'resources, A>
{
    fn compare<E>(
        left: &DataTypeAssertion,
        right: &DataTypeAssertion,
        checkpoint: &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<Ordering, E> {
        left.compare_checked(right, &mut || checkpoint())
    }

    fn from_contenders<E>(
        contest: &CheckedValueContest<'_, 'memory, 'resources, A, DataTypeAssertion>,
        contenders: &[usize],
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        Self::from_contenders(contest, contenders, checkpoint)
    }
}
