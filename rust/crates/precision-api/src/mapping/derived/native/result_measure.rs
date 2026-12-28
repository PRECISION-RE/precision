use super::super::AnalysisRevisionMapping;
use super::prepared_native_projection::PreparedNativeProjection;
use super::publication_mapping::NativePublicationMapping;
use super::report_encoding_work::ReportEncodingWork;
use crate::mapping::response::ResponseMeasure;
use precision_contract::precision::{analysis::v1 as wire, annotation::v1 as annotation};
use precision_journal::{AnalysisRevision, PublicationOutcome};
use precision_operations::{
    NativeCachePreparation, NativeProducerError, OperationError, StaticCacheOutcome,
};
use precision_pass_host::PassBudget;

#[cfg(test)]
mod tests;

/// Complete result lengths from scoped metadata and the original report.
pub(super) struct NativeResultMeasure;

impl NativeResultMeasure {
    const MESSAGE_FIELDS: usize = 4;
    const CACHE_WRITE_ALTERNATIVES: usize = 4;
    const PUBLICATION_ALTERNATIVES: usize = 4;
    const CANDIDATE_LENGTH_SLOTS: usize = 2;
    const CANDIDATE_WORKSPACE_BYTES: usize = size_of::<NativeCachePreparation<'_>>()
        + size_of::<StaticCacheOutcome>()
        + size_of::<[precision_journal::CacheWriteOutcome; Self::CACHE_WRITE_ALTERNATIVES]>()
        + size_of::<u64>() * Self::CANDIDATE_LENGTH_SLOTS
        + size_of::<ReportEncodingWork>() * 2
        + size_of::<Result<(u64, ReportEncodingWork), OperationError>>();
    const VIEW_WORKSPACE_BYTES: usize = size_of::<wire::NativeAnalysisResultView<'_>>()
        + AnalysisRevisionMapping::VIEW_WORKSPACE_BYTES
        + size_of::<annotation::AnalysisRevisionView<'_>>()
        + size_of::<wire::AnalyzeStaticResponseView<'_>>()
        + size_of::<wire::NativePublicationOutcomeView<'_>>()
        + size_of::<wire::NativeReportCacheOutcomeView<'_>>()
        + ReportEncodingWork::FAILURE_STORAGE_BYTES;

    /// Exact complete result without copying its report or identity text.
    ///
    /// # Errors
    /// Original cumulative admission, traversal, codec or deadline failure.
    pub(super) fn length(
        prepared: &PreparedNativeProjection,
        read_revision: AnalysisRevision,
        publication: &PublicationOutcome,
        cache: &StaticCacheOutcome,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<u64, OperationError> {
        let encoding = measure.encoding;
        let (report_bytes, report_work) =
            ReportEncodingWork::length_with_work(&prepared.report, encoding, budget)?;
        Self::with_report_measure(
            prepared,
            read_revision,
            publication,
            cache,
            (report_bytes, report_work),
            measure,
            budget,
        )
        .map(|(bytes, _)| bytes)
    }

    /// Maximum complete result over the candidate's possible durable outcomes.
    ///
    /// # Errors
    /// Original cumulative admission, traversal, codec or deadline failure.
    pub(super) fn maximum_length_with_work(
        prepared: &PreparedNativeProjection,
        read_revision: AnalysisRevision,
        cache: NativeCachePreparation<'_>,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<(u64, ReportEncodingWork), OperationError> {
        budget
            .charge_payload(Self::CANDIDATE_WORKSPACE_BYTES)
            .map_err(NativeProducerError::from)?;
        let (report_bytes, report_work) =
            ReportEncodingWork::length_with_work(&prepared.report, measure.encoding, budget)?;
        match cache {
            NativeCachePreparation::Complete(cache) => Self::maximum_for_cache(
                prepared,
                read_revision,
                cache,
                report_bytes,
                report_work,
                measure,
                budget,
            ),
            NativeCachePreparation::Publish(witness) => {
                let mut maximum = (0_u64, ReportEncodingWork::default());
                for outcome in [
                    precision_journal::CacheWriteOutcome::Stored,
                    precision_journal::CacheWriteOutcome::Unchanged,
                    precision_journal::CacheWriteOutcome::StaleIncarnation {
                        current: read_revision.incarnation,
                    },
                    precision_journal::CacheWriteOutcome::CandidateViewChanged {
                        current: read_revision,
                    },
                ] {
                    let cache = StaticCacheOutcome::Published { witness, outcome };
                    let alternative = Self::maximum_for_cache(
                        prepared,
                        read_revision,
                        &cache,
                        report_bytes,
                        report_work,
                        measure,
                        budget,
                    )?;
                    maximum.0 = maximum.0.max(alternative.0);
                    maximum.1 = maximum.1.maximum(alternative.1);
                }
                Ok(maximum)
            }
        }
    }

    fn maximum_for_cache(
        prepared: &PreparedNativeProjection,
        read_revision: AnalysisRevision,
        cache: &StaticCacheOutcome,
        report_bytes: u64,
        report_work: ReportEncodingWork,
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<(u64, ReportEncodingWork), OperationError> {
        budget
            .charge_payload(
                size_of::<AnalysisRevision>()
                    + size_of::<[PublicationOutcome; Self::PUBLICATION_ALTERNATIVES]>()
                    + size_of::<u64>(),
            )
            .map_err(NativeProducerError::from)?;
        let revision = AnalysisRevisionMapping::completion_capacity(read_revision);
        let mut maximum = (0_u64, ReportEncodingWork::default());
        for publication in [
            PublicationOutcome::Stored { revision },
            PublicationOutcome::Unchanged { revision },
            PublicationOutcome::Stale { revision },
            PublicationOutcome::Excluded { revision },
        ] {
            let alternative = Self::with_report_measure(
                prepared,
                read_revision,
                &publication,
                cache,
                (report_bytes, report_work),
                measure,
                budget,
            )?;
            maximum.0 = maximum.0.max(alternative.0);
            maximum.1 = maximum.1.maximum(alternative.1);
        }
        Ok(maximum)
    }

    fn with_report_measure(
        prepared: &PreparedNativeProjection,
        read_revision: AnalysisRevision,
        publication: &PublicationOutcome,
        cache: &StaticCacheOutcome,
        report: (u64, ReportEncodingWork),
        measure: &ResponseMeasure,
        budget: &mut PassBudget<'_>,
    ) -> Result<(u64, ReportEncodingWork), OperationError> {
        let (report_bytes, report_work) = report;
        let encoding = measure.encoding;
        let (metadata_bytes, mut work) = Self::with_view(
            &prepared.namespace_id,
            read_revision,
            publication,
            cache,
            budget,
            |view, budget, work| {
                work.view_length(&view, encoding, budget)
                    .map(|bytes| (bytes, work))
            },
        )?;
        budget
            .charge_payload(size_of::<wire::AnalyzeStaticResponse>())
            .map_err(NativeProducerError::from)?;
        let empty_bytes =
            ReportEncodingWork::length(&wire::AnalyzeStaticResponse::default(), encoding, budget)?;
        let bytes = measure
            .replace_present_message(metadata_bytes, empty_bytes, report_bytes)
            .map_err(|cause| NativeProducerError::ResponseMeasurement(Box::new(cause)))?;
        budget.checkpoint().map_err(NativeProducerError::from)?;
        work.include(report_work)
            .map_err(ReportEncodingWork::failure)?;
        Ok((bytes, work))
    }

    fn with_view<R>(
        namespace: &str,
        read_revision: AnalysisRevision,
        publication: &PublicationOutcome,
        cache: &StaticCacheOutcome,
        budget: &mut PassBudget<'_>,
        visitor: impl FnOnce(
            wire::NativeAnalysisResultView<'_>,
            &mut PassBudget<'_>,
            ReportEncodingWork,
        ) -> Result<R, OperationError>,
    ) -> Result<R, OperationError> {
        budget
            .charge_payload(Self::VIEW_WORKSPACE_BYTES)
            .map_err(NativeProducerError::from)?;
        let mut work = ReportEncodingWork::default();
        for _ in 0..Self::MESSAGE_FIELDS {
            work.message_slot(&mut || budget.charge_entries(1))
                .map_err(ReportEncodingWork::failure)?;
        }
        for value in [read_revision.canonical.get(), read_revision.derived.get()] {
            if value != 0 {
                work.unsigned(value, &mut || budget.charge_entries(1))
                    .map_err(ReportEncodingWork::failure)?;
            }
        }
        AnalysisRevisionMapping::with_view(read_revision, |read_revision| {
            NativePublicationMapping::with_view(
                publication,
                budget,
                &mut work,
                |publication, budget, work| {
                    NativePublicationMapping::with_cache_view(
                        cache,
                        budget,
                        work,
                        |cache, budget, work| {
                            visitor(
                                wire::NativeAnalysisResultView {
                                    namespace_id: namespace,
                                    read_revision: buffa::MessageFieldView::set(
                                        read_revision.clone(),
                                    ),
                                    report: buffa::MessageFieldView::set(
                                        wire::AnalyzeStaticResponseView::default(),
                                    ),
                                    publication: buffa::MessageFieldView::set(publication),
                                    cache: buffa::MessageFieldView::set(cache),
                                    ..Default::default()
                                },
                                budget,
                                std::mem::take(work),
                            )
                        },
                    )
                },
            )
        })
    }
}
