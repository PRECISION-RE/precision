use super::super::AnalysisRevisionMapping;
use super::report_encoding_work::ReportEncodingWork;
use precision_contract::precision::analysis::v1 as wire;
use precision_journal::{CacheWriteOutcome, PublicationOutcome};
use precision_operations::{NativeProducerError, OperationError};
use precision_operations::{ProviderRole, StaticCacheOutcome};
use precision_pass_host::PassBudget;
use precision_reproducibility::UncachedReason;

#[cfg(test)]
mod tests;

/// Exact report-cache and namespace publication outcomes with their original stamps.
pub(crate) struct NativePublicationMapping;

impl NativePublicationMapping {
    const PUBLISHED_CACHE_MESSAGE_SLOTS: usize = 2;
    /// Fixed publication view, boxed revision and its scoped identity buffers.
    pub(super) const VIEW_WORKSPACE_BYTES: usize = AnalysisRevisionMapping::VIEW_WORKSPACE_BYTES
        + size_of::<precision_contract::precision::annotation::v1::AnalysisRevisionView<'_>>()
        + size_of::<wire::NativePublicationOutcomeView<'_>>()
        + ReportEncodingWork::FAILURE_STORAGE_BYTES;

    /// Actual publication fields borrowed under the original budget during the callback.
    ///
    /// # Errors
    /// Original fixed-view admission or callback failure.
    pub(super) fn with_view<R>(
        outcome: &PublicationOutcome,
        budget: &mut PassBudget<'_>,
        work: &mut ReportEncodingWork,
        visitor: impl FnOnce(
            wire::NativePublicationOutcomeView<'_>,
            &mut PassBudget<'_>,
            &mut ReportEncodingWork,
        ) -> Result<R, OperationError>,
    ) -> Result<R, OperationError> {
        use wire::__buffa::view::oneof::native_publication_outcome::Outcome;
        budget
            .charge_payload(Self::VIEW_WORKSPACE_BYTES)
            .map_err(NativeProducerError::from)?;
        let revision = match outcome {
            PublicationOutcome::Stored { revision }
            | PublicationOutcome::Unchanged { revision }
            | PublicationOutcome::Stale { revision }
            | PublicationOutcome::Excluded { revision } => *revision,
        };
        work.message_slot(&mut || budget.charge_entries(1))
            .map_err(ReportEncodingWork::failure)?;
        for value in [revision.canonical.get(), revision.derived.get()] {
            if value != 0 {
                work.unsigned(value, &mut || budget.charge_entries(1))
                    .map_err(ReportEncodingWork::failure)?;
            }
        }
        AnalysisRevisionMapping::with_view(revision, |revision| {
            let revision = Box::new(revision.clone());
            let outcome = match outcome {
                PublicationOutcome::Stored { .. } => Outcome::Stored(revision),
                PublicationOutcome::Unchanged { .. } => Outcome::Unchanged(revision),
                PublicationOutcome::Stale { .. } => Outcome::Stale(revision),
                PublicationOutcome::Excluded { .. } => Outcome::Excluded(revision),
            };
            visitor(
                wire::NativePublicationOutcomeView {
                    outcome: Some(outcome),
                    ..Default::default()
                },
                budget,
                work,
            )
        })
    }

    pub(super) fn publication(outcome: &PublicationOutcome) -> wire::NativePublicationOutcome {
        use wire::native_publication_outcome::Outcome;
        let outcome = match outcome {
            PublicationOutcome::Stored { revision } => {
                Outcome::Stored(Box::new(AnalysisRevisionMapping::revision(*revision)))
            }
            PublicationOutcome::Unchanged { revision } => {
                Outcome::Unchanged(Box::new(AnalysisRevisionMapping::revision(*revision)))
            }
            PublicationOutcome::Stale { revision } => {
                Outcome::Stale(Box::new(AnalysisRevisionMapping::revision(*revision)))
            }
            PublicationOutcome::Excluded { revision } => {
                Outcome::Excluded(Box::new(AnalysisRevisionMapping::revision(*revision)))
            }
        };
        wire::NativePublicationOutcome {
            outcome: Some(outcome),
            ..Default::default()
        }
    }

    pub(crate) fn cache(outcome: &StaticCacheOutcome) -> wire::NativeReportCacheOutcome {
        use wire::native_report_cache_outcome::Outcome;
        let outcome = match outcome {
            StaticCacheOutcome::Hit { witness } => Outcome::Hit(witness.to_string()),
            StaticCacheOutcome::Published { witness, outcome } => {
                Outcome::Published(Box::new(wire::NativePublishedReport {
                    witness: witness.to_string(),
                    outcome: Self::cache_write(*outcome).into(),
                    ..Default::default()
                }))
            }
            StaticCacheOutcome::Uncached { provider, cause } => {
                Outcome::Uncached(Box::new(wire::NativeUncachedReport {
                    provider: Self::provider(*provider).into(),
                    cause: Self::uncached_reason(*cause).into(),
                    ..Default::default()
                }))
            }
        };
        wire::NativeReportCacheOutcome {
            outcome: Some(outcome),
            ..Default::default()
        }
    }

    fn provider(provider: ProviderRole) -> wire::NativeProviderRole {
        match provider {
            ProviderRole::LoadOrigin => wire::NativeProviderRole::NATIVE_PROVIDER_ROLE_LOAD_ORIGIN,
            ProviderRole::PrimaryDecoder => {
                wire::NativeProviderRole::NATIVE_PROVIDER_ROLE_PRIMARY_DECODER
            }
            ProviderRole::Metadata => wire::NativeProviderRole::NATIVE_PROVIDER_ROLE_METADATA,
            ProviderRole::NativeAnalysis => {
                wire::NativeProviderRole::NATIVE_PROVIDER_ROLE_NATIVE_ANALYSIS
            }
        }
    }

    fn uncached_reason(cause: UncachedReason) -> wire::NativeUncachedReason {
        match cause {
            UncachedReason::UnknownProvider => {
                wire::NativeUncachedReason::NATIVE_UNCACHED_REASON_UNKNOWN_PROVIDER
            }
            UncachedReason::MutableConfiguration => {
                wire::NativeUncachedReason::NATIVE_UNCACHED_REASON_MUTABLE_CONFIGURATION
            }
            UncachedReason::MissingArtifact => {
                wire::NativeUncachedReason::NATIVE_UNCACHED_REASON_MISSING_ARTIFACT
            }
            UncachedReason::UnidentifiedExternalInput => {
                wire::NativeUncachedReason::NATIVE_UNCACHED_REASON_UNIDENTIFIED_EXTERNAL_INPUT
            }
        }
    }

    /// Cache view, live boxed messages and scoped identity buffers for this outcome.
    pub(super) fn cache_view_workspace(outcome: &StaticCacheOutcome) -> usize {
        let nested = match outcome {
            StaticCacheOutcome::Hit { .. } => precision_binary_model::SHA256_HEX_CHARS,
            StaticCacheOutcome::Published { outcome, .. } => {
                size_of::<wire::NativePublishedReportView<'_>>()
                    + size_of::<wire::NativeCacheWriteOutcomeView<'_>>()
                    + precision_binary_model::SHA256_HEX_CHARS
                    + if matches!(outcome, CacheWriteOutcome::StaleIncarnation { .. }) {
                        precision_binary_model::SHA256_HEX_CHARS
                    } else {
                        0
                    }
            }
            StaticCacheOutcome::Uncached { .. } => size_of::<wire::NativeUncachedReportView<'_>>(),
        };
        size_of::<wire::NativeReportCacheOutcomeView<'_>>()
            + nested
            + ReportEncodingWork::FAILURE_STORAGE_BYTES
    }

    /// Complete cache outcome borrowed under its original budget during the callback.
    ///
    /// # Errors
    /// Original view admission, encoding-work or callback failure.
    pub(super) fn with_cache_view<R>(
        outcome: &StaticCacheOutcome,
        budget: &mut PassBudget<'_>,
        work: &mut ReportEncodingWork,
        visitor: impl FnOnce(
            wire::NativeReportCacheOutcomeView<'_>,
            &mut PassBudget<'_>,
            &mut ReportEncodingWork,
        ) -> Result<R, OperationError>,
    ) -> Result<R, OperationError> {
        use wire::__buffa::view::oneof::native_report_cache_outcome::Outcome;
        budget
            .charge_payload(Self::cache_view_workspace(outcome))
            .map_err(NativeProducerError::from)?;
        let slots = match outcome {
            StaticCacheOutcome::Hit { .. } => 0,
            StaticCacheOutcome::Published { .. } => Self::PUBLISHED_CACHE_MESSAGE_SLOTS,
            StaticCacheOutcome::Uncached { .. } => 1,
        };
        for _ in 0..slots {
            work.message_slot(&mut || budget.charge_entries(1))
                .map_err(ReportEncodingWork::failure)?;
        }
        match outcome {
            StaticCacheOutcome::Hit { witness } => witness.with_hexadecimal_text(|witness| {
                visitor(
                    wire::NativeReportCacheOutcomeView {
                        outcome: Some(Outcome::Hit(witness)),
                        ..Default::default()
                    },
                    budget,
                    work,
                )
            }),
            StaticCacheOutcome::Published { witness, outcome } => {
                witness.with_hexadecimal_text(|witness| {
                    Self::with_cache_write_view(*outcome, |outcome| {
                        let published = wire::NativePublishedReportView {
                            witness,
                            outcome: buffa::MessageFieldView::set(outcome),
                            ..Default::default()
                        };
                        visitor(
                            wire::NativeReportCacheOutcomeView {
                                outcome: Some(Outcome::Published(Box::new(published))),
                                ..Default::default()
                            },
                            budget,
                            work,
                        )
                    })
                })
            }
            StaticCacheOutcome::Uncached { provider, cause } => visitor(
                wire::NativeReportCacheOutcomeView {
                    outcome: Some(Outcome::Uncached(Box::new(
                        wire::NativeUncachedReportView {
                            provider: Self::provider(*provider).into(),
                            cause: Self::uncached_reason(*cause).into(),
                            ..Default::default()
                        },
                    ))),
                    ..Default::default()
                },
                budget,
                work,
            ),
        }
    }

    fn with_cache_write_view<R>(
        outcome: CacheWriteOutcome,
        visitor: impl FnOnce(wire::NativeCacheWriteOutcomeView<'_>) -> R,
    ) -> R {
        use wire::__buffa::view::oneof::native_cache_write_outcome::Outcome;
        match outcome {
            CacheWriteOutcome::Stored => visitor(wire::NativeCacheWriteOutcomeView {
                outcome: Some(Outcome::Stored(true)),
                ..Default::default()
            }),
            CacheWriteOutcome::Unchanged => visitor(wire::NativeCacheWriteOutcomeView {
                outcome: Some(Outcome::Unchanged(true)),
                ..Default::default()
            }),
            CacheWriteOutcome::CandidateViewChanged { .. } => {
                visitor(wire::NativeCacheWriteOutcomeView {
                    outcome: Some(Outcome::CandidateViewChanged(true)),
                    ..Default::default()
                })
            }
            CacheWriteOutcome::StaleIncarnation { current } => {
                current.with_hexadecimal_text(|current| {
                    visitor(wire::NativeCacheWriteOutcomeView {
                        outcome: Some(Outcome::StaleIncarnation(current)),
                        ..Default::default()
                    })
                })
            }
        }
    }

    fn cache_write(outcome: CacheWriteOutcome) -> wire::NativeCacheWriteOutcome {
        use wire::native_cache_write_outcome::Outcome;
        let outcome = match outcome {
            CacheWriteOutcome::StaleIncarnation { current } => {
                Outcome::StaleIncarnation(current.to_string())
            }
            CacheWriteOutcome::Stored => Outcome::Stored(true),
            CacheWriteOutcome::Unchanged => Outcome::Unchanged(true),
            CacheWriteOutcome::CandidateViewChanged { .. } => Outcome::CandidateViewChanged(true),
        };
        wire::NativeCacheWriteOutcome {
            outcome: Some(outcome),
            ..Default::default()
        }
    }
}
