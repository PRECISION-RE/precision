use precision_binary_model::InputIdentity;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::super::assessed_group::AssessedGroup;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scalar_value::ScalarValue;
use super::super::scoped_fixed_scalar::ScopedFixedScalar;
use super::super::scoped_fixed_support::ScopedFixedSupport;
use super::ScopedTypeGraph;
use super::prototype_evidence_domain::PrototypeEvidenceDomain;
use super::scoped_constraint_evidence::ScopedConstraintEvidence;
use crate::PrototypeAssertion;

/// Contradicted prototype supports and eligible evidence under one account.
pub(in crate::arbitration) struct ScopedPrototypeEvidenceSupports<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    supports: ScopedConstraintEvidence<
        'memory,
        'resources,
        A,
        ScopedFixedSupport<'memory, 'resources, A, PrototypeAssertion>,
    >,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedPrototypeEvidenceSupports<'memory, 'resources, A>
{
    /// Retains the original contradicted supports and grouped applicable evidence.
    pub(in crate::arbitration) fn collect<E>(
        group: &AssessedGroup<'_, '_, 'memory, 'resources, A>,
        original: &ScopedFixedScalar<'_, 'memory, 'resources, A, PrototypeAssertion>,
        analysed: &[InputIdentity],
        types: &ScopedTypeGraph<'_, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Self>, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let declarations = match original.value() {
            ScalarValue::Absent => return Ok(None),
            ScalarValue::Resolved { support } => std::slice::from_ref(support),
            ScalarValue::Unresolved { candidates } => candidates.as_slice(),
        };
        let memory = group.memory;
        let domain_frame = memory
            .reserve(
                size_of::<PrototypeEvidenceDomain<'_, '_, '_, 'memory, 'resources, A>>() as u64,
            )
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let supports = {
            let domain = PrototypeEvidenceDomain {
                declarations,
                entries: group.entries(),
                analysed,
                graph: types,
                memory,
            };
            ScopedConstraintEvidence::collect(&domain, memory, checkpoint)?
        };
        drop(domain_frame);
        let Some(supports) = supports else {
            return Ok(None);
        };
        let frame_bytes = size_of::<Self>()
            - size_of::<
                ScopedConstraintEvidence<
                    'memory,
                    'resources,
                    A,
                    ScopedFixedSupport<'memory, 'resources, A, PrototypeAssertion>,
                >,
            >();
        let frame = memory
            .reserve(frame_bytes as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        Ok(Some(Self {
            supports,
            _frame: frame,
        }))
    }

    pub(in crate::arbitration) fn declarations(
        &self,
    ) -> &[ScopedFixedSupport<'memory, 'resources, A, PrototypeAssertion>] {
        self.supports.declarations()
    }
    pub(in crate::arbitration) fn evidence(
        &self,
    ) -> &[ScopedFixedSupport<'memory, 'resources, A, PrototypeAssertion>] {
        self.supports.evidence()
    }
    pub(in crate::arbitration) fn wire_declarations(&self) -> &dyn precision_wire_model::WireValue {
        self.supports.wire_declarations()
    }
    pub(in crate::arbitration) fn wire_evidence(&self) -> &dyn precision_wire_model::WireValue {
        self.supports.wire_evidence()
    }
}
