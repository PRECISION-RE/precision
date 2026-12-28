use super::super::super::{StaticMapping, tracked_attribution_mapping::TrackedAttributionMapping};
use super::super::AnalysisRevisionMapping;
#[cfg(test)]
use super::NativeRecipeMapping;
use super::admission::NativeProjectionAdmission;
use super::publication_mapping::NativePublicationMapping;
use crate::ErrorCodes;
use precision_attribution::TrackedAttribution;
use precision_contract::precision::analysis::v1 as wire;
use precision_journal::{
    AnalysisSummary, CatalogUsage, NamespaceUnverified, UnverifiedFigure, UnverifiedOperation,
};
#[cfg(test)]
use precision_journal::{NamespaceState, PendingCause, RetentionHold};
use precision_operations::{InvocationState, OperationError, QualifiedAnalysisResult};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
#[cfg(test)]
mod tests;
#[cfg(test)]
use super::constants::{CONFIRMING_OPERATION, RECOVERY_CONFIRMING_OPERATION, retention_remedy};

/// Complete native catalog, original observations and independently handled results.
pub(crate) struct NativeAnalysisMapping;

impl NativeAnalysisMapping {
    /// The coherent revision and the counts of the catalog; every collection is read through its paged listing.
    pub(crate) fn status_summary(
        summary: &AnalysisSummary,
        invocations: usize,
        usage: &CatalogUsage,
        limits: &ResourceBounds,
        unverified: &[NamespaceUnverified],
    ) -> wire::GetNativeAnalysisStatusResponse {
        wire::GetNativeAnalysisStatusResponse {
            revision: AnalysisRevisionMapping::revision(summary.revision).into(),
            selected_count: u64::try_from(summary.selected).unwrap_or(u64::MAX),
            namespace_count: summary.namespace_count,
            invocation_count: u64::try_from(invocations).unwrap_or(u64::MAX),
            cumulative_bytes: summary.cumulative_bytes,
            usage: Self::usage(usage, limits).into(),
            unverified_namespaces: unverified.iter().map(Self::unverified).collect(),
            ..Default::default()
        }
    }

    /// A namespace the pass memory could not verify: the operation, the limit and the figure with its label, and the
    /// remedy that never states a lower bound as an exact figure.
    pub(crate) fn unverified(outcome: &NamespaceUnverified) -> wire::NativeUnverifiedNamespace {
        let operation = match outcome.operation {
            UnverifiedOperation::HeaderValidation => "header_validation",
            UnverifiedOperation::AttestationRow => "attestation_row",
            UnverifiedOperation::RowValidation => "row_validation",
        };
        let (figure_kind, remedy) = match outcome.figure {
            UnverifiedFigure::Exact(bytes) => (
                "exact",
                format!("raise the pass memory to at least {bytes}"),
            ),
            UnverifiedFigure::LowerBound(bytes) => (
                "lower_bound",
                format!(
                    "raise the pass memory above {}: the operation needs at least {bytes}",
                    outcome.limit
                ),
            ),
        };
        wire::NativeUnverifiedNamespace {
            namespace_id: outcome.namespace.identity().to_string(),
            operation: operation.to_owned(),
            bound: "pass_memory".to_owned(),
            limit: outcome.limit,
            figure: outcome.figure.bytes(),
            figure_kind: figure_kind.to_owned(),
            remedy,
            ..Default::default()
        }
    }

    /// The units of the catalogue with the limits they are judged against.
    pub(crate) fn usage(usage: &CatalogUsage, limits: &ResourceBounds) -> wire::NativeCatalogUsage {
        wire::NativeCatalogUsage {
            namespaces: usage.namespaces,
            physical_headers: usage.physical_headers,
            namespace_bytes: usage.namespace_bytes,
            attestation_bytes: usage.attestation_bytes,
            control_bytes: usage.control_bytes,
            lifecycle_bytes: usage.lifecycle_bytes,
            reserved_lifecycle_bytes: usage.reserved_lifecycle_bytes,
            actual_bytes: usage.actual_bytes(),
            output_bytes: usage.output_bytes(),
            reserved_bytes: usage.reserved_bytes(),
            byte_limit: limits.limit(ResourceBound::DerivedCacheSize),
            namespace_limit: limits.limit(ResourceBound::DerivedCacheCount),
            over_limit: !usage.exceeded(limits).is_empty(),
            historical_headers: usage.historical_headers,
            invalid_headers: usage.invalid_headers,
            out_of_envelope_bytes: usage.out_of_envelope_bytes,
            ..Default::default()
        }
    }

    /// A namespace state; `retention` is the figures of a namespace held by a retention bound.
    #[cfg(test)]
    pub(crate) fn namespace_state(
        state: &NamespaceState,
        retention: Option<&RetentionHold>,
    ) -> wire::NativeNamespaceState {
        use wire::native_namespace_state::State;
        let state = match state {
            NamespaceState::Current => State::Current(true),
            NamespaceState::Pending { cause } => {
                State::Pending(Box::new(Self::pending(cause, retention)))
            }
        };
        wire::NativeNamespaceState {
            state: Some(state),
            ..Default::default()
        }
    }

    #[cfg(test)]
    fn pending(
        cause: &PendingCause,
        retention: Option<&RetentionHold>,
    ) -> wire::NativePendingCause {
        use wire::native_pending_cause::Cause;
        let cause = match cause {
            PendingCause::ChangedReads => Cause::ChangedReads(true),
            PendingCause::MissingOutput => Cause::MissingOutput(true),
            PendingCause::ReconstructionRequired => Cause::ReconstructionRequired(true),
            PendingCause::Invoking => Cause::Invoking(true),
            PendingCause::UnavailableProducer { producer } => {
                Cause::UnavailableProducer(Box::new(NativeRecipeMapping::producer(producer)))
            }
            PendingCause::RecipeChanged => Cause::RecipeChanged(true),
            PendingCause::Cycle { namespaces } => {
                Cause::Cycle(Box::new(wire::NativeDependencyCycle {
                    namespaces: namespaces
                        .iter()
                        .map(|namespace| namespace.identity().to_string())
                        .collect(),
                    ..Default::default()
                }))
            }
            PendingCause::Drift {
                confirmed,
                observed,
            } => Cause::Drift(Box::new(wire::NativeDrift {
                confirmed_content_digest: confirmed.to_string(),
                observed_content_digest: observed.to_string(),
                confirming_operation: CONFIRMING_OPERATION.to_owned(),
                ..Default::default()
            })),
            PendingCause::BaselineUnavailable {
                candidate,
                evidence,
            } => Cause::BaselineUnavailable(Box::new(wire::NativeBaselineUnavailable {
                candidate_content_digest: candidate.to_string(),
                evidence_address: evidence.identity().to_string(),
                confirming_operation: RECOVERY_CONFIRMING_OPERATION.to_owned(),
                ..Default::default()
            })),
            PendingCause::RetentionBound { limit } => {
                Cause::RetentionBound(Box::new(wire::NativeRetentionBound {
                    bound: limit.name().to_owned(),
                    remedy: retention_remedy(*limit).to_owned(),
                    limit: retention.map_or(0, |hold| hold.limit_value),
                    measure: retention.map_or(0, |hold| hold.measure),
                    ..Default::default()
                }))
            }
        };
        wire::NativePendingCause {
            cause: Some(cause),
            ..Default::default()
        }
    }

    pub(crate) fn invocation(state: &InvocationState) -> wire::NativeInvocationState {
        use wire::native_invocation_state::State;
        let state = match state {
            InvocationState::Reconstructing => State::Reconstructing(true),
            InvocationState::Invoking => State::Invoking(true),
            InvocationState::Refused { cause } => State::Refused(Box::new(Self::refusal(cause))),
            InvocationState::Completed { outcome } => {
                State::Completed(Box::new(NativePublicationMapping::publication(outcome)))
            }
        };
        wire::NativeInvocationState {
            state: Some(state),
            ..Default::default()
        }
    }

    pub(crate) fn refusal(error: &OperationError) -> wire::NativeOperationRefusal {
        wire::NativeOperationRefusal {
            code: ErrorCodes::code(error).as_str().to_owned(),
            message: ErrorCodes::public_message(error),
            response_capacity:
                super::response_capacity_mapping::NativeResponseCapacityMapping::owned(error).into(),
            ..Default::default()
        }
    }

    pub(crate) fn prepare_produced(
        prepared: precision_operations::PreparedNativeAnalysis<'_>,
        decoder: &str,
        initiated_by: &TrackedAttribution,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<
        (
            super::prepared_native_projection::PreparedNativeProjection,
            precision_contract::precision::annotation::v1::TrackedAttribution,
        ),
        precision_operations::OperationError,
    > {
        NativeProjectionAdmission::caller::<wire::ProduceNativeAnalysisResponse>(
            initiated_by,
            budget,
        )?;
        Ok((
            Self::prepare_report(prepared, decoder, budget)?,
            TrackedAttributionMapping::attribution(initiated_by),
        ))
    }

    pub(super) fn prepare_report(
        prepared: precision_operations::PreparedNativeAnalysis<'_>,
        decoder: &str,
        budget: &mut precision_pass_host::PassBudget<'_>,
    ) -> Result<super::prepared_native_projection::PreparedNativeProjection, OperationError> {
        NativeProjectionAdmission::prepared(&prepared, decoder, budget)?;
        Ok(
            super::prepared_native_projection::PreparedNativeProjection::builder()
                .namespace_id(prepared.namespace.identity().to_string())
                .read_revision(AnalysisRevisionMapping::revision(prepared.read_revision))
                .report(StaticMapping::analysis_borrowed(
                    prepared.report,
                    &prepared.input.to_string(),
                    decoder,
                ))
                .build(),
        )
    }

    pub(crate) fn produced_prepared(
        result: &QualifiedAnalysisResult,
        prepared: (
            super::prepared_native_projection::PreparedNativeProjection,
            precision_contract::precision::annotation::v1::TrackedAttribution,
        ),
    ) -> wire::ProduceNativeAnalysisResponse {
        let (analysis, initiated_by) = prepared;
        wire::ProduceNativeAnalysisResponse {
            result: Self::result_prepared(result, analysis).into(),
            initiated_by: initiated_by.into(),
            ..Default::default()
        }
    }

    pub(super) fn result_prepared(
        result: &QualifiedAnalysisResult,
        prepared: super::prepared_native_projection::PreparedNativeProjection,
    ) -> wire::NativeAnalysisResult {
        wire::NativeAnalysisResult {
            namespace_id: prepared.namespace_id,
            read_revision: prepared.read_revision.into(),
            report: prepared.report.into(),
            publication: NativePublicationMapping::publication(&result.publication).into(),
            cache: NativePublicationMapping::cache(result.analysis.cache()).into(),
            ..Default::default()
        }
    }
}
