use precision_binary_model::StageAddress;
use precision_resource_bounds::ResourceAdmission;
use precision_wire_model::{NodeVisitor, WireValue};

use super::claim_standings::ClaimStandings;
use super::effective_value_projection::EffectiveValueProjection;
use super::scoped_comment_resolution::ScopedCommentResolution;
use super::scoped_convention_selection::ScopedConventionSelection;
use super::scoped_fixed_fact::ScopedFixedFact;
use super::scoped_function_fact::ScopedFunctionFact;
use super::scoped_name_resolution::ScopedNameResolution;
use super::set::ScopedSetResolution;
use super::typing::{ScopedDataTypeResolution, ScopedPrototypeResolution};
use crate::{CrossReference, ReferenceAssertion, ReturnBehavior, SetAssertion, SwitchLayout};

/// Effective fact value with its complete original scoped owners.
pub(super) enum ScopedEffectiveValue<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    DataType(ScopedDataTypeResolution<'claims, 'memory, 'resources, A>),
    Prototype(ScopedPrototypeResolution<'claims, 'memory, 'resources, A>),
    CallingConvention(ScopedConventionSelection<'claims, 'memory, 'resources, A>),
    SwitchLayout(ScopedFixedFact<'claims, 'memory, 'resources, A, SwitchLayout>),
    SwitchTargets(
        ScopedSetResolution<
            'claims,
            'memory,
            'resources,
            A,
            StageAddress,
            SetAssertion<StageAddress>,
        >,
    ),
    CrossReferences(
        ScopedSetResolution<'claims, 'memory, 'resources, A, CrossReference, ReferenceAssertion>,
    ),
    CallTargets(
        ScopedSetResolution<
            'claims,
            'memory,
            'resources,
            A,
            StageAddress,
            SetAssertion<StageAddress>,
        >,
    ),
    FunctionBoundaries(ScopedFunctionFact<'claims, 'memory, 'resources, A>),
    NoReturn(ScopedFixedFact<'claims, 'memory, 'resources, A, ReturnBehavior>),
    Name(ScopedNameResolution<'claims, 'memory, 'resources, A>),
    Comments(ScopedCommentResolution<'memory, 'resources, A>),
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedEffectiveValue<'_, '_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedEffectiveValue")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> WireValue for ScopedEffectiveValue<'_, '_, '_, A> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> std::ops::ControlFlow<()> {
        match self {
            Self::DataType(value) => value.visit_root(visitor),
            Self::Prototype(value) => value.visit_root(visitor),
            Self::CallingConvention(value) => value.visit_root(visitor),
            Self::SwitchLayout(value) => value.visit_root(visitor),
            Self::SwitchTargets(value) => {
                EffectiveValueProjection::SwitchTargets(&value.wire_value()).visit_root(visitor)
            }
            Self::CrossReferences(value) => {
                EffectiveValueProjection::CrossReferences(&value.wire_value()).visit_root(visitor)
            }
            Self::CallTargets(value) => {
                EffectiveValueProjection::CallTargets(&value.wire_value()).visit_root(visitor)
            }
            Self::FunctionBoundaries(value) => value.visit_root(visitor),
            Self::NoReturn(value) => value.visit_root(visitor),
            Self::Name(value) => value.visit_root(visitor),
            Self::Comments(value) => value.visit_root(visitor),
        }
    }
}

impl<A: ResourceAdmission + ?Sized> ScopedEffectiveValue<'_, '_, '_, A> {
    /// Inline value already covered by its owned child reservations.
    pub(super) fn admitted_inline_bytes(&self) -> u64 {
        match self {
            Self::DataType(value) => size_of_val(value) as u64,
            Self::Prototype(value) => size_of_val(value) as u64,
            Self::CallingConvention(value) => size_of_val(value) as u64,
            Self::SwitchLayout(value) => size_of_val(value) as u64,
            Self::SwitchTargets(value) | Self::CallTargets(value) => size_of_val(value) as u64,
            Self::CrossReferences(value) => size_of_val(value) as u64,
            Self::FunctionBoundaries(value) => size_of_val(value) as u64,
            Self::NoReturn(value) => size_of_val(value) as u64,
            Self::Name(value) => size_of_val(value) as u64,
            Self::Comments(value) => size_of_val(value) as u64,
        }
    }

    pub(super) fn proves_no_return(&self) -> bool {
        matches!(self, Self::NoReturn(value) if value.scalar().value().proves_no_return())
    }

    /// Claim standings while the associated value owners remain admitted.
    pub(super) fn standings(&self) -> &ClaimStandings {
        match self {
            Self::DataType(value) => value.standings(),
            Self::Prototype(value) => value.standings(),
            Self::CallingConvention(value) => value.scalar().contest().standings(),
            Self::SwitchLayout(value) => value.scalar().contest().standings(),
            Self::SwitchTargets(value) | Self::CallTargets(value) => value.standings(),
            Self::CrossReferences(value) => value.standings(),
            Self::FunctionBoundaries(value) => value.scalar().contest().standings(),
            Self::NoReturn(value) => value.scalar().contest().standings(),
            Self::Name(value) => value.standings(),
            Self::Comments(value) => value.standings(),
        }
    }
}
