use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_store::Store;

use super::report_publication::publish_report;
use super::{
    AcceptedNativeAnalysis, NativeAnalysisPublication, NativePublicationOrigin,
    PreparedDisposition, StaticCacheOutcome, StoredReportIdentity,
};
use crate::service::derived_publication::NativeCandidate;
use crate::{CacheKey, Journal, JournalError, PublicationResources};

impl<S: Store> Journal<S> {
    /// Publishes the output of the accepted native pass.
    ///
    /// The qualified namespace and its report cache are committed together.
    ///
    /// # Errors
    ///
    /// Original source, resource, store or uncertain commit refusal.
    pub fn publish_accepted_native_analysis(
        &self,
        accepted: AcceptedNativeAnalysis<'_>,
    ) -> Result<ControlFlow<(), NativeAnalysisPublication>, JournalError> {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let AcceptedNativeAnalysis {
            prepared,
            input,
            capability,
            producer,
            enclosing,
        } = accepted;
        if !input.snapshot().belongs_to(self.instance) {
            return Err(JournalError::NativeSnapshotMismatch);
        }
        let resources = PublicationResources::builder()
            .producer(&producer)
            .enclosing_context(&enclosing)
            .build();
        resources.validate_execution()?;
        resources.validate_certificate_context(input.context())?;
        // The key and the digest of a report to publish, taken before the publication consumes them.
        // A qualified production serves its claims, so its report is not handed to the queries.
        let publishing = match &prepared.disposition {
            PreparedDisposition::Publish { key, payload } if capability.is_none() => {
                Some((key.clone(), InputIdentity::of_content(payload)))
            }
            PreparedDisposition::Publish { .. } | PreparedDisposition::Complete(_) => None,
        };
        let (cache, namespace) = match (capability, prepared.namespace) {
            (Some(capability), Some(namespace)) => {
                let witness = input.return_witness();
                let cache = match &prepared.disposition {
                    PreparedDisposition::Publish { key, payload } => {
                        Some((key, payload.as_slice()))
                    }
                    PreparedDisposition::Complete(StaticCacheOutcome::Hit { witness: actual }) => {
                        if *actual != witness {
                            return Err(crate::DerivedError::from(
                                crate::DerivedOutputError::CacheWitnessMismatch {
                                    expected: witness,
                                    actual: *actual,
                                },
                            )
                            .into());
                        }
                        None
                    }
                    PreparedDisposition::Complete(
                        StaticCacheOutcome::Published { .. } | StaticCacheOutcome::Uncached { .. },
                    ) => {
                        return Err(JournalError::NativeCandidateMismatch {
                            field: "cache witness",
                        });
                    }
                };
                let candidate = NativeCandidate {
                    claims: namespace.claims,
                    reads: namespace.reads,
                    qualification: namespace.qualification,
                };
                let origin = NativePublicationOrigin::Accepted(&input);
                let ControlFlow::Continue((publication, written)) = self
                    .publish_native_candidate(capability, origin, candidate, &resources, cache)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                let outcome = match prepared.disposition {
                    PreparedDisposition::Publish { .. } => StaticCacheOutcome::Published {
                        witness,
                        outcome: written.ok_or(JournalError::NativeCandidateMismatch {
                            field: "cache outcome",
                        })?,
                    },
                    PreparedDisposition::Complete(outcome) => outcome,
                };
                (outcome, Some(publication))
            }
            (None, None) => {
                let ControlFlow::Continue(outcome) =
                    publish_report(self, prepared.disposition, &resources)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                (outcome, None)
            }
            _ => {
                return Err(JournalError::NativeCandidateMismatch {
                    field: "qualification",
                });
            }
        };
        drop(input);
        let stored = match publishing {
            Some((key, content)) => self.published_report(key, content),
            None => prepared.stored,
        };
        Ok(ControlFlow::Continue(NativeAnalysisPublication {
            report: prepared.report,
            cache,
            stored,
            retained_bytes: prepared.retained_bytes,
            namespace,
        }))
    }

    /// Identity of the stored report that holds the published payload, when the cache holds it.
    ///
    /// The publication stands without it: a reader then reads and decodes the stored report.
    fn published_report(
        &self,
        key: CacheKey,
        content: InputIdentity,
    ) -> Option<StoredReportIdentity> {
        match self.inspect_cached_row(&key, |row| (row.content, row.written)) {
            Ok(ControlFlow::Continue(Some((actual, written)))) if actual == content => Some(
                StoredReportIdentity::builder()
                    .journal(self.instance)
                    .key(key)
                    .content(content)
                    .written(written)
                    .build(),
            ),
            Ok(_) => None,
            Err(error) => {
                tracing::warn!(%error, "the published report cannot be read back");
                None
            }
        }
    }
}
