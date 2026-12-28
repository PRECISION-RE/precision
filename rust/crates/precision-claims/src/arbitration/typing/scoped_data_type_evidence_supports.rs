use precision_binary_model::InputIdentity;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};

use super::super::assessed_group::AssessedGroup;
use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scoped_data_type_scalar::ScopedDataTypeScalar;
use super::super::scoped_data_type_support::ScopedDataTypeSupport;
use super::super::scoped_scalar_value::ScopedScalarValue;
use super::ScopedTypeGraph;
use super::data_type_evidence_domain::DataTypeEvidenceDomain;
use super::scoped_constraint_evidence::ScopedConstraintEvidence;

/// Contradicted data type supports and eligible evidence under one account.
pub(in crate::arbitration) struct ScopedDataTypeEvidenceSupports<
    'memory,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    supports: ScopedConstraintEvidence<
        'memory,
        'resources,
        A,
        ScopedDataTypeSupport<'memory, 'resources, A>,
    >,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedDataTypeEvidenceSupports<'memory, 'resources, A>
{
    /// Retains original contradicted supports and grouped applicable evidence.
    pub(in crate::arbitration) fn collect<E>(
        group: &AssessedGroup<'_, '_, 'memory, 'resources, A>,
        original: &ScopedDataTypeScalar<'_, 'memory, 'resources, A>,
        analysed: &[InputIdentity],
        types: &ScopedTypeGraph<'_, 'memory, 'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<Self>, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let declarations = match original.value() {
            ScopedScalarValue::Absent => return Ok(None),
            ScopedScalarValue::Resolved(support) => std::slice::from_ref(support),
            ScopedScalarValue::Unresolved(candidates) => candidates.as_slice(),
        };
        let memory = group.memory;
        let domain_frame = memory
            .reserve(size_of::<DataTypeEvidenceDomain<'_, '_, '_, 'memory, 'resources, A>>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let supports = {
            let domain = DataTypeEvidenceDomain {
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
                    ScopedDataTypeSupport<'memory, 'resources, A>,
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
    ) -> &[ScopedDataTypeSupport<'memory, 'resources, A>] {
        self.supports.declarations()
    }
    pub(in crate::arbitration) fn evidence(
        &self,
    ) -> &[ScopedDataTypeSupport<'memory, 'resources, A>] {
        self.supports.evidence()
    }
    pub(in crate::arbitration) fn wire_declarations(&self) -> &dyn precision_wire_model::WireValue {
        self.supports.wire_declarations()
    }
    pub(in crate::arbitration) fn wire_evidence(&self) -> &dyn precision_wire_model::WireValue {
        self.supports.wire_evidence()
    }
}
