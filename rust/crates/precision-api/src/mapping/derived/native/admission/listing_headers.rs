use super::NativeProjectionAdmission;
use precision_contract::precision::{analysis::v1 as wire, annotation::v1 as annotation};
use precision_operations::OperationError;
use precision_pass_host::{BudgetPayloadWriter, PassBudget};
use std::fmt::Write as _;

impl NativeProjectionAdmission {
    pub(in super::super) fn display(
        value: impl std::fmt::Display,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<String>(budget)?;
        let mut writer = BudgetPayloadWriter::new(budget);
        let formatted = write!(writer, "{value}");
        if let Some(cause) = writer.take_failure() {
            return Err(Self::stopped(cause));
        }
        formatted.map_err(|source| {
            precision_operations::NativeProducerError::DiagnosticFormat(source).into()
        })
    }

    pub(super) fn attribution(
        value: &precision_attribution::TrackedAttribution,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        use precision_attribution::TrackedAttribution;
        Self::storage::<annotation::TrackedAttribution>(budget)?;
        match value {
            TrackedAttribution::Complete(value) => {
                Self::storage::<annotation::CompleteAttribution>(budget)?;
                Self::text(value.client().as_str(), budget)?;
                Self::text(value.author().as_str(), budget)?;
                if let Some(llm) = value.llm() {
                    Self::storage::<annotation::LlmParticipation>(budget)?;
                    if let Some(model) = llm.model() {
                        Self::text(model.as_str(), budget)?;
                    }
                }
            }
            TrackedAttribution::Reduced(value) => {
                Self::storage::<annotation::ReducedAttribution>(budget)?;
                Self::text(value.client().as_str(), budget)?;
            }
            TrackedAttribution::Minimal(value) => {
                Self::storage::<annotation::MinimalAttribution>(budget)?;
                Self::text(value.client().as_str(), budget)?;
            }
        }
        Ok(())
    }

    fn producer(
        value: &precision_claims::Producer,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::NativeProducerIdentity>(budget)?;
        Self::text(value.name().as_str(), budget)?;
        Self::text(value.version().as_str(), budget)
    }

    fn request(
        value: &precision_claims::AnalysisRequest,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::NativeAnalysisRequestRecord>(budget)?;
        Self::display(value.input, budget)?;
        Self::producer(&value.producer, budget)?;
        for _ in &value.additional_entries {
            Self::storage::<u64>(budget)?;
        }
        Ok(())
    }

    pub(in super::super) fn selection(
        value: &precision_claims::SelectedAnalysis,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::NativeSelectedAnalysis>(budget)?;
        Self::display(value.namespace.identity(), budget)?;
        Self::request(&value.request, budget)?;
        Self::attribution(&value.selected_by, budget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_attribution::{ClientName, MinimalAttribution, TrackedAttribution};
    use precision_binary_model::{InputIdentity, VirtualAddress};
    use precision_claims::{
        AnalysisRequest, NamespaceId, Producer, ProducerName, ProducerVersion, SelectedAnalysis,
    };
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

    #[test]
    fn repeated_request_storage_is_admitted_before_a_nested_selection_copy() {
        let selection = SelectedAnalysis::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(
                b"nested-selection",
            )))
            .request(
                AnalysisRequest::builder()
                    .input(InputIdentity::of_content(b"input"))
                    .producer(
                        Producer::builder()
                            .name(ProducerName::new("native").unwrap())
                            .version(ProducerVersion::new("fixture").unwrap())
                            .build(),
                    )
                    .additional_entries((0..1000).map(VirtualAddress::new).collect())
                    .minimum_string_characters(4)
                    .build(),
            )
            .selected_by(TrackedAttribution::Minimal(MinimalAttribution::new(
                ClientName::new("fixture").unwrap(),
            )))
            .build();
        let bounds = ResourceBounds::builder().pass_memory_bytes(4096).build();
        assert!(size_of::<wire::NativeSelectedAnalysis>() < 4096);
        assert!(selection.request.additional_entries.len() * size_of::<u64>() > 4096);
        let context = NativeProjectionAdmission::context(
            &bounds,
            std::sync::Arc::new(precision_clock::ManualClock::new()),
        );
        let failure =
            super::super::super::listing_mapping::NativeListingMapping::project_selection(
                &selection,
                &mut PassBudget::new(&context),
            )
            .unwrap_err();
        assert!(matches!(
            super::super::super::test_support::bound(&failure),
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                ..
            }
        ));
        let admitted =
            NativeProjectionAdmission::with_budget(&ResourceBounds::default(), |budget| {
                NativeProjectionAdmission::selection(&selection, budget)?;
                Ok(
                    super::super::super::listing_mapping::NativeListingMapping::selection(
                        &selection,
                    ),
                )
            })
            .unwrap();
        assert_eq!(
            admitted.request.entry_points,
            (0..1000).collect::<Vec<u64>>()
        );
    }
}
