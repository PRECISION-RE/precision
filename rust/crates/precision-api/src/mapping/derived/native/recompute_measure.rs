use super::super::AnalysisRevisionMapping;
use super::prepared_native_projection::PreparedNativeProjection;
use super::report_encoding_work::ReportEncodingWork;
use super::result_measure::NativeResultMeasure;
use crate::mapping::response::ResponseMeasure;
use precision_contract::precision::{analysis::v1 as wire, annotation::v1 as annotation};
use precision_journal::{AnalysisRevision, PublicationOutcome};
use precision_operations::{
    NativeCachePreparation, NativeProducerError, OperationError, StaticCacheOutcome,
};
use precision_pass_host::PassBudget;

#[cfg(test)]
mod tests;

/// Complete recompute item payloads and their actual repeated-field framing.
pub(super) struct NativeRecomputeMeasure;

impl NativeRecomputeMeasure {
    const ITEM_MESSAGE_FIELDS: usize = 2;
    const ITEM_WORK_BYTES: usize = size_of::<ReportEncodingWork>()
        + size_of::<Result<ReportEncodingWork, OperationError>>()
        + ReportEncodingWork::FAILURE_STORAGE_BYTES;
    const PUBLISHED_VIEW_BYTES: usize = size_of::<wire::NativeRecomputeResultView<'_>>()
        + AnalysisRevisionMapping::VIEW_WORKSPACE_BYTES
        + size_of::<annotation::AnalysisRevisionView<'_>>()
        + size_of::<wire::NativeAnalysisResultView<'_>>();
    const TEMPLATE_BYTES: usize = size_of::<wire::RecomputeSelectedAnalysisResponse>()
        + size_of::<wire::RecomputeSelectedAnalysisResponse>()
        + size_of::<wire::NativeRecomputeResult>()
        + size_of::<wire::NativeRecomputeResult>()
        + ReportEncodingWork::FAILURE_STORAGE_BYTES;
    const REFUSAL_VIEW_BYTES: usize = size_of::<wire::NativeRecomputeResultView<'_>>()
        + AnalysisRevisionMapping::VIEW_WORKSPACE_BYTES
        + size_of::<annotation::AnalysisRevisionView<'_>>()
        + size_of::<wire::NativeOperationRefusalView<'_>>()
        + size_of::<wire::NativeOperationRefusalView<'_>>()
        + size_of::<wire::NativeResponseCapacityDetailsView<'_>>();
    const STOP_TEMPLATE_BYTES: usize = size_of::<wire::RecomputeSelectedAnalysisResponse>()
        + size_of::<wire::RecomputeSelectedAnalysisResponse>()
        + size_of::<wire::NativeOperationRefusal>()
        + size_of::<wire::NativeOperationRefusal>()
        + ReportEncodingWork::FAILURE_STORAGE_BYTES;

    /// Original initiating-attribution envelope under the coordinator's existing account.
    ///
    /// # Errors
    /// Original cumulative memory, traversal, codec or deadline failure.
    pub(super) fn empty_response(
        response: &wire::RecomputeSelectedAnalysisResponse,
        encoding: crate::mapping::response::ResponseEncoding,
        budget: &mut PassBudget<'_>,
    ) -> Result<ResponseMeasure, OperationError> {
        budget
            .charge_payload(Self::ITEM_WORK_BYTES + ResponseMeasure::construction_bytes())
            .map_err(NativeProducerError::from)?;
        let work = Self::envelope_work(response, budget)?;
        let bytes = work.owned_length(response, encoding, budget)?;
        ResponseMeasure::from_empty_length(encoding, bytes)
            .map_err(|cause| NativeProducerError::ResponseMeasurement(Box::new(cause)).into())
    }

    fn envelope_work(
        response: &wire::RecomputeSelectedAnalysisResponse,
        budget: &mut PassBudget<'_>,
    ) -> Result<ReportEncodingWork, OperationError> {
        let mut work = ReportEncodingWork::default();
        if response.initiated_by.is_set() {
            work.message_slot(&mut || budget.charge_entries(1))
                .map_err(ReportEncodingWork::failure)?;
            if let Some(level) = &response.initiated_by.level {
                work.message_slot(&mut || budget.charge_entries(1))
                    .map_err(ReportEncodingWork::failure)?;
                if let precision_contract::precision::annotation::v1::tracked_attribution::Level::Complete(complete) = level
                    && complete.llm.is_set()
                {
                    work.message_slot(&mut || budget.charge_entries(1)).map_err(ReportEncodingWork::failure)?;
                }
            }
        }
        Ok(work)
    }

    /// Final response metadata including a possible terminal diagnostic.
    pub(super) fn completion_envelope_work(
        response: &wire::RecomputeSelectedAnalysisResponse,
        terminal_details: &wire::NativeResponseCapacityDetailsView<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ReportEncodingWork, OperationError> {
        let mut work = Self::envelope_work(response, budget)?;
        work.message_slot(&mut || budget.charge_entries(1))
            .map_err(ReportEncodingWork::failure)?;
        work.include(
            super::response_capacity_mapping::NativeResponseCapacityMapping::work(
                terminal_details,
                &mut || budget.charge_entries(1),
            )
            .map_err(ReportEncodingWork::failure)?,
        )
        .map_err(ReportEncodingWork::failure)?;
        Ok(work)
    }

    /// Final refused item metadata before the actual attempt.
    pub(super) fn refusal_work(
        observed_revision: AnalysisRevision,
        details: Option<&wire::NativeResponseCapacityDetailsView<'_>>,
        budget: &mut PassBudget<'_>,
    ) -> Result<ReportEncodingWork, OperationError> {
        let mut work = Self::item_work(observed_revision, budget)?;
        if let Some(details) = details {
            work.include(
                super::response_capacity_mapping::NativeResponseCapacityMapping::work(
                    details,
                    &mut || budget.charge_entries(1),
                )
                .map_err(ReportEncodingWork::failure)?,
            )
            .map_err(ReportEncodingWork::failure)?;
        }
        Ok(work)
    }

    /// Actual initiating envelope plus the original completed result contributions.
    ///
    /// # Errors
    /// Original cumulative resource, codec, arithmetic or deadline refusal.
    pub(super) fn prefix(
        response: &wire::RecomputeSelectedAnalysisResponse,
        count: usize,
        contributions: u64,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError> {
        budget
            .charge_payload(Self::ITEM_WORK_BYTES + size_of::<[(&str, usize, u64); 1]>())
            .map_err(NativeProducerError::from)?;
        Self::envelope_work(response, budget)?.envelope_length(
            response,
            &[("results", count, contributions)],
            measure,
            budget,
        )
    }

    /// Complete published item with its original namespace and observed revision.
    ///
    /// # Errors
    /// Original cumulative admission, codec, traversal or deadline failure.
    pub(super) fn published(
        prepared: &PreparedNativeProjection,
        read_revision: AnalysisRevision,
        observed_revision: AnalysisRevision,
        publication: &PublicationOutcome,
        cache: &StaticCacheOutcome,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError> {
        let result_bytes = NativeResultMeasure::length(
            prepared,
            read_revision,
            publication,
            cache,
            measure,
            budget,
        )?;
        Self::with_result_length(prepared, observed_revision, result_bytes, measure, budget)
    }

    /// Complete candidate item over its possible publication and cache outcomes.
    ///
    /// # Errors
    /// Original cumulative admission, traversal, codec or deadline failure.
    pub(super) fn candidate_with_work(
        prepared: &PreparedNativeProjection,
        read_revision: AnalysisRevision,
        observed_revision: AnalysisRevision,
        cache: NativeCachePreparation<'_>,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<(u64, ReportEncodingWork), OperationError> {
        let (result_bytes, mut work) = NativeResultMeasure::maximum_length_with_work(
            prepared,
            read_revision,
            cache,
            measure,
            budget,
        )?;
        let bytes =
            Self::with_result_length(prepared, observed_revision, result_bytes, measure, budget)?;
        work.include(Self::item_work(observed_revision, budget)?)
            .map_err(ReportEncodingWork::failure)?;
        Ok((bytes, work))
    }

    fn with_result_length(
        prepared: &PreparedNativeProjection,
        observed_revision: AnalysisRevision,
        result_bytes: u64,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError> {
        let metadata_bytes = Self::with_published_metadata_view(
            &prepared.namespace_id,
            observed_revision,
            budget,
            |view, budget, work| work.view_length(&view, measure.encoding, budget),
        )?;
        budget
            .charge_payload(size_of::<wire::NativeAnalysisResult>())
            .map_err(NativeProducerError::from)?;
        let empty_bytes = ReportEncodingWork::default().owned_length(
            &wire::NativeAnalysisResult::default(),
            measure.encoding,
            budget,
        )?;
        let bytes = measure
            .replace_present_message(metadata_bytes, empty_bytes, result_bytes)
            .map_err(|cause| NativeProducerError::ResponseMeasurement(Box::new(cause)))?;
        budget.checkpoint().map_err(NativeProducerError::from)?;
        Ok(bytes)
    }

    fn with_published_metadata_view<R>(
        namespace: &str,
        observed_revision: AnalysisRevision,
        budget: &mut PassBudget<'_>,
        visitor: impl FnOnce(
            wire::NativeRecomputeResultView<'_>,
            &mut PassBudget<'_>,
            ReportEncodingWork,
        ) -> Result<R, OperationError>,
    ) -> Result<R, OperationError> {
        budget
            .charge_payload(Self::PUBLISHED_VIEW_BYTES)
            .map_err(NativeProducerError::from)?;
        let work = Self::item_work(observed_revision, budget)?;
        AnalysisRevisionMapping::with_view(observed_revision, |observed| {
            let view = wire::NativeRecomputeResultView {
                namespace_id: namespace,
                observed_revision: buffa::MessageFieldView::set(observed.clone()),
                outcome: Some(
                    wire::__buffa::view::oneof::native_recompute_result::Outcome::Published(
                        Box::new(wire::NativeAnalysisResultView::default()),
                    ),
                ),
                ..Default::default()
            };
            visitor(view, budget, work)
        })
    }

    /// Repeated result contribution from its actual generated singleton envelope.
    ///
    /// # Errors
    /// Original cumulative admission, codec, framing or deadline failure.
    pub(super) fn contribution(
        item_bytes: u64,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError> {
        if measure.encoding.is_json() {
            return Ok(item_bytes);
        }
        budget
            .charge_payload(Self::TEMPLATE_BYTES)
            .map_err(NativeProducerError::from)?;
        let mut work = ReportEncodingWork::default();
        work.message_slot(&mut || budget.charge_entries(1))
            .map_err(ReportEncodingWork::failure)?;
        let singleton = wire::RecomputeSelectedAnalysisResponse {
            results: vec![wire::NativeRecomputeResult::default()],
            ..Default::default()
        };
        let singleton_bytes = work.owned_length(&singleton, measure.encoding, budget)?;
        let empty_bytes = ReportEncodingWork::default().owned_length(
            &wire::RecomputeSelectedAnalysisResponse::default(),
            measure.encoding,
            budget,
        )?;
        let previous_bytes = ReportEncodingWork::default().owned_length(
            &wire::NativeRecomputeResult::default(),
            measure.encoding,
            budget,
        )?;
        let replaced = measure
            .replace_present_message(singleton_bytes, previous_bytes, item_bytes)
            .map_err(|cause| NativeProducerError::ResponseMeasurement(Box::new(cause)))?;
        ResponseMeasure::repeated_contribution(replaced, empty_bytes)
            .map_err(|cause| NativeProducerError::ResponseMeasurement(Box::new(cause)).into())
    }

    /// Complete refusal item borrowed from its original prepaid diagnostic.
    ///
    /// # Errors
    /// Original cumulative admission, traversal, codec or deadline failure.
    pub(super) fn refused(
        namespace: &str,
        observed_revision: AnalysisRevision,
        refusal: wire::NativeOperationRefusalView<'_>,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError> {
        Self::with_refused_view(
            namespace,
            observed_revision,
            refusal,
            budget,
            |view, budget, work| work.view_length(&view, measure.encoding, budget),
        )
    }

    fn with_refused_view<R>(
        namespace: &str,
        observed_revision: AnalysisRevision,
        refusal: wire::NativeOperationRefusalView<'_>,
        budget: &mut PassBudget<'_>,
        visitor: impl FnOnce(
            wire::NativeRecomputeResultView<'_>,
            &mut PassBudget<'_>,
            ReportEncodingWork,
        ) -> Result<R, OperationError>,
    ) -> Result<R, OperationError> {
        budget
            .charge_payload(Self::REFUSAL_VIEW_BYTES)
            .map_err(NativeProducerError::from)?;
        let work = Self::refusal_work(
            observed_revision,
            refusal.response_capacity.as_option(),
            budget,
        )?;
        AnalysisRevisionMapping::with_view(observed_revision, |observed| {
            let view = wire::NativeRecomputeResultView {
                namespace_id: namespace,
                observed_revision: buffa::MessageFieldView::set(observed.clone()),
                outcome: Some(
                    wire::__buffa::view::oneof::native_recompute_result::Outcome::Refused(
                        Box::new(refusal),
                    ),
                ),
                ..Default::default()
            };
            visitor(view, budget, work)
        })
    }

    /// Complete terminal diagnostic borrowed without extracting its owned backing.
    ///
    /// # Errors
    /// Original cumulative admission, codec or deadline failure.
    pub(super) fn terminal_view(
        refusal: &wire::NativeOperationRefusalView<'_>,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError> {
        budget
            .charge_payload(size_of::<wire::NativeOperationRefusalView<'_>>())
            .map_err(NativeProducerError::from)?;
        let mut work = ReportEncodingWork::default();
        if let Some(details) = refusal.response_capacity.as_option() {
            work.include(
                super::response_capacity_mapping::NativeResponseCapacityMapping::work(
                    details,
                    &mut || budget.charge_entries(1),
                )
                .map_err(ReportEncodingWork::failure)?,
            )
            .map_err(ReportEncodingWork::failure)?;
        }
        work.view_length(refusal, measure.encoding, budget)
    }

    fn item_work(
        observed_revision: AnalysisRevision,
        budget: &mut PassBudget<'_>,
    ) -> Result<ReportEncodingWork, OperationError> {
        budget
            .charge_payload(Self::ITEM_WORK_BYTES)
            .map_err(NativeProducerError::from)?;
        let mut work = ReportEncodingWork::default();
        for _ in 0..Self::ITEM_MESSAGE_FIELDS {
            work.message_slot(&mut || budget.charge_entries(1))
                .map_err(ReportEncodingWork::failure)?;
        }
        for value in [
            observed_revision.canonical.get(),
            observed_revision.derived.get(),
        ] {
            if value != 0 {
                work.unsigned(value, &mut || budget.charge_entries(1))
                    .map_err(ReportEncodingWork::failure)?;
            }
        }
        Ok(work)
    }

    /// Adds the terminal field to the complete original response prefix.
    ///
    /// # Errors
    /// Original cumulative admission, codec, framing or deadline failure.
    pub(super) fn with_stop(
        parent_bytes: u64,
        terminal_bytes: u64,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError> {
        budget
            .charge_payload(Self::STOP_TEMPLATE_BYTES)
            .map_err(NativeProducerError::from)?;
        let mut work = ReportEncodingWork::default();
        work.message_slot(&mut || budget.charge_entries(1))
            .map_err(ReportEncodingWork::failure)?;
        let singleton = wire::RecomputeSelectedAnalysisResponse {
            stop: wire::NativeOperationRefusal::default().into(),
            ..Default::default()
        };
        let singleton_bytes = work.owned_length(&singleton, measure.encoding, budget)?;
        let empty_bytes = ReportEncodingWork::default().owned_length(
            &wire::RecomputeSelectedAnalysisResponse::default(),
            measure.encoding,
            budget,
        )?;
        let previous_bytes = ReportEncodingWork::default().owned_length(
            &wire::NativeOperationRefusal::default(),
            measure.encoding,
            budget,
        )?;
        let bytes = measure
            .add_absent_message(
                parent_bytes,
                singleton_bytes,
                empty_bytes,
                previous_bytes,
                terminal_bytes,
            )
            .map_err(|cause| NativeProducerError::ResponseMeasurement(Box::new(cause)))?;
        budget.checkpoint().map_err(NativeProducerError::from)?;
        Ok(bytes)
    }
}
