use super::NativeProjectionAdmission;
use precision_contract::precision::{annotation::v1 as wire, location::v1 as location};
use precision_operations::OperationError;
use precision_pass_host::PassBudget;

impl NativeProjectionAdmission {
    pub(in super::super) fn claim(
        value: &precision_claims::Claim,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::ClaimRecord>(budget)?;
        Self::display(value.id(), budget)?;
        let content = value.content();
        Self::fact(content.fact(), budget)?;
        Self::claim_value(content.value(), budget)?;
        Self::text(content.producer().name().as_str(), budget)?;
        Self::text(content.producer().version().as_str(), budget)?;
        Self::attribution(content.attribution(), budget)?;
        if let Some(anchor) = content.anchor() {
            Self::storage::<wire::ClaimImageAnchor>(budget)?;
            Self::display(anchor.input(), budget)?;
        }
        if let Some(detail) = content.detail() {
            Self::text(detail.as_str(), budget)?;
        }
        for fact in content.dependencies() {
            Self::fact(*fact, budget)?;
        }
        if let Some(decision) = content.decision() {
            Self::decision(decision, budget)?;
        }
        Ok(())
    }

    fn claim_value(
        value: &precision_claims::FactValue,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        use precision_claims::FactValue;
        Self::storage::<wire::ClaimValue>(budget)?;
        match value {
            FactValue::CallTargets { targets } | FactValue::SwitchTargets { targets } => {
                Self::storage::<wire::TargetSetAssertion>(budget)?;
                for _ in targets.members() {
                    Self::storage::<location::StagedAddress>(budget)?;
                }
            }
            FactValue::CrossReferences { .. } => {
                Self::storage::<wire::ReferenceAssertion>(budget)?;
                Self::storage::<location::StagedAddress>(budget)?;
            }
            FactValue::FunctionBoundaries { body } => {
                Self::storage::<wire::FunctionBodyAssertion>(budget)?;
                for _ in body.ranges() {
                    Self::staged_range(budget)?;
                }
            }
            FactValue::Name { name, .. } => {
                Self::storage::<wire::NameAssertion>(budget)?;
                Self::text(name.as_str(), budget)?;
            }
            FactValue::Comment { text } => Self::text(text.as_str(), budget)?,
            FactValue::NoReturn { .. } => {}
            FactValue::SwitchLayout { layout } => {
                Self::storage::<wire::SwitchLayoutAssertion>(budget)?;
                Self::staged_range(budget)?;
                if let precision_claims::SwitchEntryEncoding::Relative { .. } = layout.encoding() {
                    Self::storage::<location::StagedAddress>(budget)?;
                }
            }
            FactValue::DataType { assertion } => Self::data_type(assertion, budget)?,
            FactValue::Prototype { assertion } => Self::prototype(assertion, budget)?,
            FactValue::CallingConvention { assertion } => Self::convention(assertion, budget)?,
        }
        Ok(())
    }

    pub(super) fn revision(
        value: precision_journal::AnalysisRevision,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::AnalysisRevision>(budget)?;
        Self::display(value.incarnation, budget)?;
        Self::display(value.view, budget)
    }

    fn decision(
        value: &precision_claims::ClaimDecision,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::ClaimDecision>(budget)?;
        Self::display(value.conflict(), budget)?;
        for predecessor in value.predecessors() {
            Self::display(predecessor, budget)?;
        }
        if let Some(member) = value.member() {
            Self::storage::<wire::ConflictMemberIdentity>(budget)?;
            if matches!(
                member,
                precision_claims::ConflictMember::CrossReference { .. }
            ) {
                Self::storage::<wire::CrossReferenceIdentity>(budget)?;
            }
            Self::storage::<location::StagedAddress>(budget)?;
        }
        if let Some(analysis) = value.analysis() {
            Self::storage::<wire::ExaminedAnalysis>(budget)?;
            Self::revision(analysis.revision, budget)?;
            for entry in &analysis.namespaces {
                Self::examined_namespace(entry, budget)?;
            }
        }
        Ok(())
    }

    fn examined_namespace(
        value: &precision_claims::ExaminedNamespaceEntry,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::ExaminedNamespace>(budget)?;
        match value {
            precision_claims::ExaminedNamespaceEntry::Inline(value) => {
                Self::display(value.namespace.identity(), budget)?;
                Self::revision(value.read_revision, budget)?;
                for read in value.reads.observations() {
                    Self::read(read, budget)?;
                }
                for reference in &value.references {
                    Self::reference(reference, budget)?;
                }
            }
            precision_claims::ExaminedNamespaceEntry::Referenced(value) => {
                Self::display(value.namespace.identity(), budget)?;
                Self::revision(value.read_revision, budget)?;
                Self::display(value.address.identity(), budget)?;
                Self::display(value.realisation.identity(), budget)?;
            }
        }
        Ok(())
    }
}
