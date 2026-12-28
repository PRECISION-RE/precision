use super::NativeProjectionAdmission;
use precision_claims::FactComponent;
use precision_contract::precision::{
    analysis::v1 as native, annotation::v1 as wire, location::v1 as location,
};
use precision_operations::OperationError;
use precision_pass_host::PassBudget;

impl NativeProjectionAdmission {
    pub(super) fn staged_range(budget: &mut PassBudget<'_>) -> Result<(), OperationError> {
        Self::storage::<location::StagedRange>(budget)?;
        Self::storage::<location::StagedAddress>(budget)
    }
    pub(super) fn fact(
        value: precision_claims::FactKey,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::FactRef>(budget)?;
        Self::storage::<wire::SubjectRef>(budget)?;
        match value.element() {
            precision_claims::Element::Address(address) => {
                Self::storage::<location::ElementRef>(budget)?;
                Self::display(address.input(), budget)?;
            }
            precision_claims::Element::Type { type_id } => Self::type_identity(type_id, budget)?,
        }
        if let Some(component) = value.component() {
            Self::storage::<wire::FactComponent>(budget)?;

            match component {
                FactComponent::Parameter { .. } | FactComponent::Return { .. } => {}
                FactComponent::TypeShape {} => Self::storage::<wire::TypeShapeComponent>(budget)?,
                FactComponent::TypeSize {} => Self::storage::<wire::TypeSizeComponent>(budget)?,
                FactComponent::ParameterCount {} => {
                    Self::storage::<wire::ParameterCountComponent>(budget)?;
                }
                FactComponent::ParameterList {} => {
                    Self::storage::<wire::ParameterListComponent>(budget)?;
                }
                FactComponent::StackCleanup {} => {
                    Self::storage::<wire::StackCleanupComponent>(budget)?;
                }
                FactComponent::Field { .. } => Self::storage::<
                    precision_contract::precision::types::v1::FieldComponent,
                >(budget)?,
            }
        }
        Ok(())
    }

    pub(super) fn selector(
        value: &precision_claims::ReadSelector,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        use precision_claims::ReadSelector;
        Self::storage::<wire::AnalysisReadSelector>(budget)?;
        match value {
            ReadSelector::Fact { fact } => Self::fact(*fact, budget)?,
            ReadSelector::Enumeration { input, .. } => {
                Self::storage::<wire::AnalysisEnumerationRead>(budget)?;
                if let Some(input) = input {
                    Self::display(input, budget)?;
                }
            }
            ReadSelector::Unmapped { input, mapping, .. } => {
                Self::storage::<wire::AnalysisUnmappedRead>(budget)?;
                Self::display(input, budget)?;
                Self::display(mapping, budget)?;
            }
            ReadSelector::Upstream { namespace } => Self::display(namespace.identity(), budget)?,
            ReadSelector::Selection | ReadSelector::Policy => {}
        }
        Ok(())
    }

    pub(super) fn read(
        value: &precision_claims::ReadObservation,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::AnalysisReadObservation>(budget)?;
        Self::selector(value.selector(), budget)?;
        Self::display(value.witness(), budget)
    }

    pub(super) fn reference(
        value: &precision_claims::NativeReference,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::QualifiedInstructionReference>(budget)?;
        Self::display(value.input(), budget)?;
        Self::storage::<location::StagedAddress>(budget)?;
        Self::storage::<location::StagedAddress>(budget)?;
        budget
            .charge_storage::<u8>(value.bytes().len())
            .map_err(Self::stopped)
    }

    /// The page fitter already reserves the outer namespace vector. Charge its nested fields before copying.
    pub(in super::super) fn examined_evidence(
        value: &precision_claims::NamespaceEvidence,
        address: precision_claims::EvidenceAddress,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::display(value.namespace.identity(), budget)?;
        Self::display(address.identity(), budget)?;
        for observation in value.reads.observations() {
            Self::read(observation, budget)?;
        }
        for reference in value.qualification.references() {
            Self::reference(reference, budget)?;
        }
        Ok(())
    }

    pub(in super::super) fn evidence(
        value: precision_journal::NamespaceEvidenceRef<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        use precision_journal::NamespaceEvidenceRef;
        Self::storage::<native::NativeEvidenceRow>(budget)?;
        match value {
            NamespaceEvidenceRef::Read(value) => Self::read(value, budget)?,
            NamespaceEvidenceRef::Reference(value) => Self::reference(value, budget)?,
            NamespaceEvidenceRef::ReturnRead(_) => {}
            NamespaceEvidenceRef::ReturnQuery(value) => {
                Self::storage::<native::NativeReturnQuery>(budget)?;
                Self::selector(value.selector(), budget)?;
            }
            NamespaceEvidenceRef::Refusal(value) => Self::qualification_refusal(value, budget)?,
        }
        Ok(())
    }

    fn qualification_refusal(
        value: &precision_static_analysis::NativeQualificationRefusal,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        use precision_static_analysis::NativeQualificationRefusal;
        Self::storage::<native::NativeQualificationRefusal>(budget)?;
        match value {
            NativeQualificationRefusal::Mapping { source, .. } => {
                Self::storage::<native::NativeMappingRefusal>(budget)?;
                Self::mapping_failure(source, budget)?;
            }
            NativeQualificationRefusal::InvalidLength { .. } => {
                Self::storage::<native::NativeInvalidLength>(budget)?;
            }
            NativeQualificationRefusal::AddressOverflow { .. } => {
                Self::storage::<native::NativeAddressOverflow>(budget)?;
            }
            NativeQualificationRefusal::Immediate { .. } => {
                Self::storage::<native::NativeImmediateRefusal>(budget)?;
            }
            NativeQualificationRefusal::Noncontiguous { .. } => {
                Self::storage::<native::NativeNoncontiguousRefusal>(budget)?;
            }
            NativeQualificationRefusal::BackingUnavailable { .. }
            | NativeQualificationRefusal::BackingMismatch { .. } => {
                Self::storage::<native::NativeBackingRefusal>(budget)?;
            }
            NativeQualificationRefusal::Decode { .. } => {
                Self::storage::<native::NativeDecodeRefusal>(budget)?;
            }
            NativeQualificationRefusal::UnprovenRoot { .. }
            | NativeQualificationRefusal::PresentationOnly { .. }
            | NativeQualificationRefusal::NotExecutable { .. } => {}
        }
        Ok(())
    }

    fn mapping_failure(
        value: &precision_binary_model::StageMappingError,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        use precision_binary_model::StageMappingError;
        Self::storage::<native::NativeMappingFailure>(budget)?;
        match value {
            StageMappingError::SegmentLengthMismatch { .. } => {
                Self::storage::<native::NativeSegmentLengthMismatch>(budget)?;
            }
            StageMappingError::OverlappingFileRanges { .. }
            | StageMappingError::OverlappingRuntimeRanges { .. } => {
                Self::storage::<native::NativeOverlappingRanges>(budget)?;
                Self::staged_range(budget)?;
                Self::staged_range(budget)?;
            }
            StageMappingError::EmptySegment
            | StageMappingError::FileOffsetOutsideMappedRanges { .. }
            | StageMappingError::RuntimeAddressOutsideMappedRanges { .. } => {}
        }
        Ok(())
    }
}
