use precision_binary_model::InputIdentity;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::assessed_group::AssessedGroup;
use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_effective_value::ScopedEffectiveValue;
use super::typing::ScopedTypeGraph;
use crate::{FactKey, FactKind};

/// One fact and its original-account effective value and standings.
pub struct ScopedResolvedFact<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    fact: FactKey,
    value: ScopedEffectiveValue<'claims, 'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedResolvedFact<'_, '_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedResolvedFact")
            .field("fact", &self.fact)
            .finish_non_exhaustive()
    }
}

impl<'claims, 'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedResolvedFact<'claims, 'memory, 'resources, A>
{
    /// Resolves the fact through the checked owner for its actual kind.
    pub(super) fn resolve<E>(
        group: &AssessedGroup<'_, 'claims, 'memory, 'resources, A>,
        analysed: &[InputIdentity],
        graph: &ScopedTypeGraph<'claims, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let mut frame = group
            .memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let value = match group.fact().kind() {
            FactKind::DataType => {
                ScopedEffectiveValue::DataType(group.data_type(analysed, graph, checkpoint)?)
            }
            FactKind::Prototype => {
                ScopedEffectiveValue::Prototype(group.prototype(analysed, graph, checkpoint)?)
            }
            FactKind::CallingConvention => {
                ScopedEffectiveValue::CallingConvention(group.convention_selection(checkpoint)?)
            }
            FactKind::SwitchLayout => {
                ScopedEffectiveValue::SwitchLayout(group.switch_layout(checkpoint)?)
            }
            FactKind::SwitchTargets => {
                ScopedEffectiveValue::SwitchTargets(group.switch_targets(checkpoint)?)
            }
            FactKind::CrossReferences => {
                ScopedEffectiveValue::CrossReferences(group.references(checkpoint)?)
            }
            FactKind::CallTargets => {
                ScopedEffectiveValue::CallTargets(group.call_targets(checkpoint)?)
            }
            FactKind::FunctionBoundaries => {
                ScopedEffectiveValue::FunctionBoundaries(group.boundaries(checkpoint)?)
            }
            FactKind::NoReturn => ScopedEffectiveValue::NoReturn(group.no_return(checkpoint)?),
            FactKind::Name => ScopedEffectiveValue::Name(group.names(checkpoint)?),
            FactKind::Comment => ScopedEffectiveValue::Comments(group.comments(checkpoint)?),
        };
        if !frame.shrink(value.admitted_inline_bytes()) {
            return Err(ResolutionAdmissionError::FactSlotAccounting);
        }
        Ok(Self {
            fact: group.fact(),
            value,
            _frame: frame,
        })
    }

    /// Fact key in semantic order.
    #[must_use]
    pub fn fact(&self) -> FactKey {
        self.fact
    }

    /// Effective value while its original grants remain live.
    #[must_use]
    pub fn value(&self) -> &dyn precision_wire_model::WireValue {
        &self.value
    }

    /// Whether this fact supplies exact resolved non-returning support.
    #[must_use]
    pub fn proves_no_return(&self) -> bool {
        self.value.proves_no_return()
    }

    /// Claim standings while the fact remains admitted.
    #[must_use]
    pub fn standings(&self) -> &super::claim_standings::ClaimStandings {
        self.value.standings()
    }
}
