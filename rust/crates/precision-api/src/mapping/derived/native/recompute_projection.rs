use super::super::super::tracked_attribution_mapping::TrackedAttributionMapping;
use super::super::AnalysisRevisionMapping;
use super::NativeAnalysisMapping;
use super::admission::{NativeProjectionAdmission, NativeRefusalReservation};
use super::error::{NativeProjectionError, NativeResponseCapacityError};
use super::prepared_native_projection::PreparedNativeProjection;
use super::recompute_capacity::NativeRecomputeCapacity;
use super::recompute_item_refusal::RecomputeItemRefusal;
use super::recompute_item_reservation::RecomputeItemReservation;
use super::recompute_measure::NativeRecomputeMeasure;
use super::reply_encoding::NativeReplyEncoding;
use super::reply_output::NativeReplyOutput;
use super::reply_storage::NativeReplyStorage;
use super::report_encoding_work::ReportEncodingWork;
use crate::ErrorCodes;
use crate::mapping::response::EncodedResponse;
use crate::mapping::response::{ResponseEncoding, ResponseMeasure};
use crate::response::RecomputeDiagnostic;
use connectrpc::ConnectError;
use precision_attribution::TrackedAttribution;
use precision_claims::SelectedAnalysis;
use precision_contract::precision::analysis::v1 as wire;
use precision_journal::AnalysisRevision;
use precision_operations::{
    NativeProducerError, OperationError, ProjectedRecomputeBatch, RecomputeProgress,
    RecomputeResult,
};
use precision_pass_host::PassBudget;
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// Reply preparation and prepaid failure completion under the original coordinator budget.
#[derive(Debug, bon::Builder)]
pub(super) struct NativeRecomputeProjection<'a> {
    initiated_by: &'a TrackedAttribution,
    encoding: ResponseEncoding,
    capacity: u64,
    server_capacity: u64,
    client_capacity: Option<u64>,
    response: Option<wire::RecomputeSelectedAnalysisResponse>,
    global: Option<NativeRefusalReservation>,
    measure: Option<ResponseMeasure>,
    terminal_bytes: Option<u64>,
    #[builder(default)]
    measured_count: usize,
    #[builder(default)]
    measured_successes: usize,
    #[builder(default)]
    contributions: u64,
    #[builder(default)]
    items: Vec<RecomputeItemReservation>,
    #[builder(default)]
    completion_work: ReportEncodingWork,
    #[builder(default)]
    reply_encoding: NativeReplyEncoding,
    #[builder(default)]
    reply_output: NativeReplyOutput,
}

impl NativeRecomputeProjection<'_> {
    const ADMISSION_FRAME_BYTES: usize =
        size_of::<(RecomputeItemRefusal, String, u64, u64, u64, u64, u64, u64)>()
            + size_of::<Option<wire::NativeResponseCapacityDetailsView<'static>>>()
            + size_of::<wire::NativeResponseCapacityDetailsView<'static>>()
            + size_of::<NativeResponseCapacityError>();

    const CANDIDATE_FRAME_BYTES: usize =
        size_of::<precision_operations::PreparedNativeAnalysis<'_>>()
            + size_of::<PreparedNativeProjection>()
            + size_of::<Result<PreparedNativeProjection, OperationError>>()
            + size_of::<Result<u64, OperationError>>() * 2
            + size_of::<AnalysisRevision>()
            + size_of::<usize>()
            + size_of::<(u64, u64, u64, u64, u64, u64, u64, u64)>()
            + size_of::<NativeResponseCapacityError>()
            + crate::errors::NativeResponseMeasurementError::source_storage_bytes::<
                NativeResponseCapacityError,
            >();

    pub(super) fn initialize(&mut self, budget: &mut PassBudget<'_>) -> Result<(), OperationError> {
        NativeProjectionAdmission::caller::<wire::RecomputeSelectedAnalysisResponse>(
            self.initiated_by,
            budget,
        )?;
        budget
            .charge_storage::<Self>(0)
            .map_err(NativeProducerError::from)?;
        let response = wire::RecomputeSelectedAnalysisResponse {
            initiated_by: TrackedAttributionMapping::attribution(self.initiated_by).into(),
            ..Default::default()
        };
        let measure = NativeRecomputeMeasure::empty_response(&response, self.encoding, budget)?;
        let terminal_details = NativeRecomputeCapacity::terminal_details(
            self.server_capacity,
            self.client_capacity,
            self.capacity,
        );
        let terminal_bytes =
            NativeRecomputeCapacity::terminal_bytes(&terminal_details, &measure, budget)?;
        let minimum = NativeRecomputeMeasure::with_stop(
            measure.empty_length(),
            terminal_bytes,
            &measure,
            budget,
        )?;
        if minimum > self.capacity {
            return Err(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::ApiResponseSize,
                    limit: self.capacity,
                    attempted: minimum,
                }
                .into(),
            );
        }
        self.global = Some(NativeRefusalReservation::reserve_global(
            budget,
            NativeRecomputeCapacity::GLOBAL_MESSAGE_BYTES as u64,
        )?);
        let completion_work =
            NativeRecomputeMeasure::completion_envelope_work(&response, &terminal_details, budget)?;
        self.reply_encoding
            .reserve_recompute(completion_work, self.encoding, budget)?;
        NativeReplyOutput::reserve_completion::<wire::RecomputeSelectedAnalysisResponse>(
            self.encoding,
            budget,
        )?;
        self.reply_output.reserve(minimum, budget)?;
        self.completion_work = completion_work;
        self.terminal_bytes = Some(terminal_bytes);
        self.measure = Some(measure);
        self.response = Some(response);
        Ok(())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one admission of an item, each reservation resting on the one before it"
    )]
    pub(super) fn admit_item(
        &mut self,
        selected: &SelectedAnalysis,
        observed: AnalysisRevision,
        failure: Option<&OperationError>,
        progress: &precision_operations::RecomputeProgress<'_, PreparedNativeProjection>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        budget
            .charge_payload(Self::ADMISSION_FRAME_BYTES)
            .map_err(NativeProducerError::from)?;
        self.measure_completed(progress, budget)?;
        NativeProjectionAdmission::recompute_item(selected.namespace, observed, budget)?;
        let response = self
            .response
            .as_mut()
            .ok_or_else(|| Self::inconsistent(NativeProjectionError::InitializationMissing))?;
        NativeReplyStorage::reserve_next(&mut response.results, self.items.len(), budget)?;
        RecomputeItemReservation::reserve_next(&mut self.items, budget)?;
        let namespace_text = NativeReplyStorage::namespace_text(selected.namespace, budget)?;
        let refusal = match failure {
            Some(cause) => RecomputeItemRefusal::Prepared(
                NativeRefusalReservation::reserve(budget)?.prepare(cause)?,
            ),
            None => RecomputeItemRefusal::Reserved(NativeRefusalReservation::reserve_candidate(
                selected.namespace,
                budget,
                NativeRecomputeCapacity::CANDIDATE_MESSAGE_BYTES as u64,
            )?),
        };
        let measure = self
            .measure
            .as_ref()
            .ok_or_else(|| Self::inconsistent(NativeProjectionError::InitializationMissing))?;
        let terminal = self
            .terminal_bytes
            .ok_or_else(|| Self::inconsistent(NativeProjectionError::InitializationMissing))?;
        let details = if failure.is_none() {
            let committed_prefix = NativeRecomputeMeasure::prefix(
                response,
                self.measured_count,
                self.contributions,
                measure,
                budget,
            )?;
            let committed_with_terminal =
                NativeRecomputeMeasure::with_stop(committed_prefix, terminal, measure, budget)?;
            Some(NativeRecomputeCapacity::candidate_template(
                wire::NativeResponseCapacityDetailsView {
                    namespace_id: &namespace_text,
                    server_limit_bytes: self.server_capacity,
                    client_limit_bytes: self.client_capacity,
                    effective_limit_bytes: self.capacity,
                    committed_prefix_bytes: committed_prefix,
                    terminal_reservation_bytes: committed_with_terminal - committed_prefix,
                    residual_bytes: self.capacity.saturating_sub(committed_with_terminal),
                    ..Default::default()
                },
            ))
        } else {
            None
        };
        let failure_bytes = match &refusal {
            RecomputeItemRefusal::Prepared(refusal) => {
                refusal.with_view(budget, |view, budget| {
                    NativeRecomputeMeasure::refused(
                        &namespace_text,
                        observed,
                        view,
                        measure,
                        budget,
                    )
                })??
            }
            RecomputeItemRefusal::Reserved(_) => NativeRecomputeCapacity::candidate_bytes(
                details.as_ref().ok_or_else(|| {
                    Self::inconsistent(NativeProjectionError::CapacityDetailsMissing)
                })?,
                observed,
                measure,
                budget,
            )?,
        };
        let failure_contribution =
            NativeRecomputeMeasure::contribution(failure_bytes, measure, budget)?;
        let contributions = self
            .contributions
            .checked_add(failure_contribution)
            .ok_or_else(|| {
                Self::inconsistent(NativeProjectionError::EncodedPrefixOverflow {
                    current: self.contributions,
                    additional: failure_contribution,
                })
            })?;
        let prefix = NativeRecomputeMeasure::prefix(
            response,
            self.measured_count + 1,
            contributions,
            measure,
            budget,
        )?;
        let required = NativeRecomputeMeasure::with_stop(prefix, terminal, measure, budget)?;
        if required > self.capacity {
            let committed_prefix = NativeRecomputeMeasure::prefix(
                response,
                self.measured_count,
                self.contributions,
                measure,
                budget,
            )?;
            let committed_with_terminal =
                NativeRecomputeMeasure::with_stop(committed_prefix, terminal, measure, budget)?;
            let singleton =
                NativeRecomputeMeasure::prefix(response, 1, failure_contribution, measure, budget)?;
            let singleton_bytes =
                NativeRecomputeMeasure::with_stop(singleton, terminal, measure, budget)?;
            self.global
                .as_mut()
                .ok_or_else(|| Self::inconsistent(NativeProjectionError::InitializationMissing))?
                .guaranteed_capacity(&NativeResponseCapacityError {
                    namespace: selected.namespace,
                    limit: self.capacity,
                    server_limit: self.server_capacity,
                    client_limit: self.client_capacity,
                    prefix_bytes: committed_prefix,
                    terminal_bytes: terminal,
                    terminal_framed_bytes: committed_with_terminal - committed_prefix,
                    residual_bytes: self.capacity.saturating_sub(committed_with_terminal),
                    singleton_bytes,
                    cumulative_bytes: required,
                })?;
            return Err(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: precision_resource_bounds::ResourceBound::ApiResponseSize,
                    limit: self.capacity,
                    attempted: required,
                }
                .into(),
            );
        }
        let mut item_work =
            NativeRecomputeMeasure::refusal_work(observed, details.as_ref(), budget)?;
        item_work
            .message_slot(&mut || budget.charge_entries(1))
            .map_err(ReportEncodingWork::failure)?;
        let mut completion_work = self.completion_work;
        completion_work
            .include(item_work)
            .map_err(ReportEncodingWork::failure)?;
        self.reply_encoding
            .reserve_recompute(completion_work, self.encoding, budget)?;
        self.reply_encoding
            .reserve_item(self.items.len(), self.encoding, budget)?;
        self.reply_output.reserve(required, budget)?;
        self.completion_work = completion_work;
        self.items.push(
            RecomputeItemReservation::builder()
                .namespace(selected.namespace)
                .observed_revision(observed)
                .failure_bytes(failure_bytes)
                .completion_work(item_work)
                .namespace_text(namespace_text)
                .refusal(refusal)
                .build(),
        );
        Ok(())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one admission of an item, each reservation resting on the one before it"
    )]
    pub(super) fn project(
        &mut self,
        prepared: precision_operations::PreparedNativeAnalysis<'_>,
        decoder: &str,
        progress: &RecomputeProgress<'_, PreparedNativeProjection>,
        budget: &mut PassBudget<'_>,
    ) -> Result<PreparedNativeProjection, OperationError> {
        budget
            .charge_payload(Self::CANDIDATE_FRAME_BYTES)
            .map_err(NativeProducerError::from)?;
        let index = progress.completed().len();
        self.measure_completed(progress, budget)?;
        let reservation = self.items.get(index).ok_or_else(|| {
            Self::inconsistent(NativeProjectionError::ItemCount {
                reserved: self.items.len(),
                completed: index + 1,
            })
        })?;
        if reservation.namespace != prepared.namespace {
            return Err(Self::inconsistent(NativeProjectionError::ItemNamespace {
                reserved: reservation.namespace,
                actual: prepared.namespace,
            }));
        }
        let observed = reservation.observed_revision;
        let projection = NativeAnalysisMapping::prepare_report(prepared, decoder, budget)?;
        let measure = self
            .measure
            .as_ref()
            .ok_or_else(|| Self::inconsistent(NativeProjectionError::InitializationMissing))?;
        let (item_bytes, mut item_work) = NativeRecomputeMeasure::candidate_with_work(
            &projection,
            prepared.read_revision,
            observed,
            prepared.cache,
            measure,
            budget,
        )?;
        let contribution = NativeRecomputeMeasure::contribution(item_bytes, measure, budget)?;
        let response = self
            .response
            .as_ref()
            .ok_or_else(|| Self::inconsistent(NativeProjectionError::InitializationMissing))?;
        let terminal = self
            .terminal_bytes
            .ok_or_else(|| Self::inconsistent(NativeProjectionError::InitializationMissing))?;
        let prefix_bytes = NativeRecomputeMeasure::prefix(
            response,
            self.measured_count,
            self.contributions,
            measure,
            budget,
        )?;
        let cumulative_contributions =
            self.contributions
                .checked_add(contribution)
                .ok_or_else(|| {
                    Self::inconsistent(NativeProjectionError::EncodedPrefixOverflow {
                        current: self.contributions,
                        additional: contribution,
                    })
                })?;
        let cumulative = NativeRecomputeMeasure::prefix(
            response,
            self.measured_count + 1,
            cumulative_contributions,
            measure,
            budget,
        )?;
        let cumulative_bytes =
            NativeRecomputeMeasure::with_stop(cumulative, terminal, measure, budget)?;
        if cumulative_bytes > self.capacity {
            let singleton =
                NativeRecomputeMeasure::prefix(response, 1, contribution, measure, budget)?;
            let singleton_bytes =
                NativeRecomputeMeasure::with_stop(singleton, terminal, measure, budget)?;
            let committed_with_terminal =
                NativeRecomputeMeasure::with_stop(prefix_bytes, terminal, measure, budget)?;
            return Err(NativeResponseCapacityError {
                namespace: prepared.namespace,
                limit: self.capacity,
                server_limit: self.server_capacity,
                client_limit: self.client_capacity,
                prefix_bytes,
                terminal_bytes: terminal,
                singleton_bytes,
                cumulative_bytes,
                residual_bytes: self.capacity.saturating_sub(committed_with_terminal),
                terminal_framed_bytes: committed_with_terminal - prefix_bytes,
            }
            .into());
        }
        item_work
            .message_slot(&mut || budget.charge_entries(1))
            .map_err(ReportEncodingWork::failure)?;
        let previous_work = self.reservation_mut(index)?.completion_work;
        let item_work = previous_work.maximum(item_work);
        let mut completion_work = self
            .completion_work
            .without(previous_work)
            .ok_or_else(|| Self::inconsistent(NativeProjectionError::CompletionWorkMismatch))?;
        completion_work
            .include(item_work)
            .map_err(ReportEncodingWork::failure)?;
        self.reply_encoding
            .reserve_recompute(completion_work, self.encoding, budget)?;
        self.reply_output.reserve(cumulative_bytes, budget)?;
        self.completion_work = completion_work;
        let reservation = self.reservation_mut(index)?;
        reservation.completion_work = item_work;
        reservation.success_bytes = Some(item_bytes);
        reservation.success_contribution = Some(contribution);
        budget.checkpoint().map_err(NativeProducerError::from)?;
        Ok(projection)
    }

    pub(super) fn measure_completed(
        &mut self,
        progress: &RecomputeProgress<'_, PreparedNativeProjection>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        let measure = self
            .measure
            .as_ref()
            .ok_or_else(|| Self::inconsistent(NativeProjectionError::InitializationMissing))?;
        if self.items.len() < progress.completed().len() {
            return Err(Self::inconsistent(NativeProjectionError::ItemCount {
                reserved: self.items.len(),
                completed: progress.completed().len(),
            }));
        }
        let pending = self
            .items
            .iter_mut()
            .zip(progress.completed())
            .skip(self.measured_count);
        for (reservation, held) in pending {
            budget.checkpoint().map_err(NativeProducerError::from)?;
            if held.namespace != reservation.namespace {
                return Err(Self::inconsistent(NativeProjectionError::ItemNamespace {
                    reserved: reservation.namespace,
                    actual: held.namespace,
                }));
            }
            budget
                .charge_payload(precision_binary_model::SHA256_HEX_CHARS)
                .map_err(NativeProducerError::from)?;
            let bytes = match &held.outcome {
                Ok(produced) => {
                    let projected = progress
                        .projections()
                        .get(self.measured_successes)
                        .ok_or_else(|| {
                            Self::inconsistent(NativeProjectionError::MissingProjection {
                                namespace: held.namespace,
                            })
                        })?;
                    NativeRecomputeMeasure::published(
                        projected,
                        produced.read_revision,
                        held.observed_revision,
                        &produced.publication,
                        produced.analysis.cache(),
                        measure,
                        budget,
                    )?
                }
                Err(cause) => held
                    .namespace
                    .identity()
                    .with_hexadecimal_text(|namespace| {
                        reservation
                            .refusal
                            .with_view(cause, budget, |view, budget| {
                                NativeRecomputeMeasure::refused(
                                    namespace,
                                    held.observed_revision,
                                    view,
                                    measure,
                                    budget,
                                )
                            })
                    })??,
            };
            let contribution = NativeRecomputeMeasure::contribution(bytes, measure, budget)?;
            if held.outcome.is_ok() {
                let reserved = reservation
                    .measured_success_contribution()
                    .map_err(Self::inconsistent)?;
                if contribution > reserved {
                    return Err(Self::inconsistent(
                        NativeProjectionError::SuccessExceedsReservation {
                            namespace: held.namespace,
                            reserved,
                            actual: contribution,
                        },
                    ));
                }
            }
            self.contributions = self
                .contributions
                .checked_add(contribution)
                .ok_or_else(|| {
                    Self::inconsistent(NativeProjectionError::EncodedPrefixOverflow {
                        current: self.contributions,
                        additional: contribution,
                    })
                })?;
            self.measured_count += 1;
            if held.outcome.is_ok() {
                self.measured_successes += 1;
            }
        }
        Ok(())
    }

    /// The reservation of the item at `index`, which every outcome measured has one of.
    fn reservation_mut(
        &mut self,
        index: usize,
    ) -> Result<&mut RecomputeItemReservation, OperationError> {
        let reserved = self.items.len();
        self.items.get_mut(index).ok_or_else(|| {
            Self::inconsistent(NativeProjectionError::ItemCount {
                reserved,
                completed: index + 1,
            })
        })
    }

    fn inconsistent(cause: NativeProjectionError) -> OperationError {
        NativeProducerError::from(cause).into()
    }

    pub(super) fn complete(
        &mut self,
        batch: ProjectedRecomputeBatch<PreparedNativeProjection>,
        budget: &mut PassBudget<'_>,
        owner: &precision_resource_bounds::ResourceRunOwner,
        diagnostic: Option<&Arc<RecomputeDiagnostic>>,
    ) -> Result<EncodedResponse<wire::RecomputeSelectedAnalysisResponse>, ConnectError> {
        let Some(mut response) = self.response.take() else {
            return match batch.outcomes {
                Err(failure) => Err(match diagnostic {
                    Some(diagnostic) => diagnostic.batch(failure),
                    None => ConnectError::new(
                        ErrorCodes::code(&failure.cause),
                        ErrorCodes::public_message(&failure.cause),
                    )
                    .with_source(failure),
                }),
                Ok(_) => Err(ErrorCodes::internal(
                    NativeProjectionError::InitializationMissing,
                )),
            };
        };
        let (results, stop) = match batch.outcomes {
            Ok(results) => (results, None),
            Err(failure) => (failure.completed, Some(failure.cause)),
        };
        if self.items.len() != results.len() {
            return Err(ErrorCodes::internal(NativeProjectionError::ItemCount {
                reserved: self.items.len(),
                completed: results.len(),
            }));
        }
        if response.results.capacity() < results.len() {
            return Err(ErrorCodes::internal(
                NativeProjectionError::CompletionCapacity {
                    reserved: response.results.capacity(),
                    required: results.len(),
                },
            ));
        }
        let mut projections = batch.projections.into_iter();
        for (held, reservation) in results.into_iter().zip(self.items.drain(..)) {
            let reserved = if held.outcome.is_ok() {
                reservation.success_bytes.ok_or_else(|| {
                    ErrorCodes::internal(NativeProjectionError::SuccessMeasurementMissing {
                        namespace: held.namespace,
                    })
                })?
            } else {
                reservation.failure_bytes.ok_or_else(|| {
                    ErrorCodes::internal(NativeProjectionError::FailureMeasurementMissing {
                        namespace: held.namespace,
                    })
                })?
            };
            let item = Self::item(held, reservation, &mut projections, owner, diagnostic)?;
            self.reply_encoding
                .bind_item(&item, self.encoding, reserved)?;
            response.results.push(item);
        }
        if projections.len() != 0 {
            return Err(ErrorCodes::internal(
                NativeProjectionError::ExtraProjection {
                    count: projections.len(),
                },
            ));
        }
        let global = self
            .global
            .take()
            .ok_or_else(|| ErrorCodes::internal(NativeProjectionError::InitializationMissing))?;
        if let Some(cause) = stop {
            response.stop = global
                .project(&cause, owner)
                .map_err(|cause| RecomputeDiagnostic::map_operation(diagnostic, cause))?
                .into();
        } else if let Err(cause) = budget.checkpoint() {
            response.stop = global
                .project(&NativeProducerError::from(cause).into(), owner)
                .map_err(|cause| RecomputeDiagnostic::map_operation(diagnostic, cause))?
                .into();
        }
        let written = self.reply_encoding.emit_recompute(
            &response,
            self.encoding,
            self.reply_output.as_mut_slice(),
            self.capacity,
        )?;
        let output = std::mem::take(&mut self.reply_output).finish(written);
        Ok(EncodedResponse::new(output, self.encoding))
    }

    fn item(
        held: RecomputeResult,
        reservation: RecomputeItemReservation,
        projections: &mut std::vec::IntoIter<PreparedNativeProjection>,
        owner: &precision_resource_bounds::ResourceRunOwner,
        diagnostic: Option<&Arc<RecomputeDiagnostic>>,
    ) -> Result<wire::NativeRecomputeResult, ConnectError> {
        use wire::native_recompute_result::Outcome;
        if held.namespace != reservation.namespace {
            return Err(ErrorCodes::internal(NativeProjectionError::ItemNamespace {
                reserved: reservation.namespace,
                actual: held.namespace,
            }));
        }
        let outcome = match held.outcome {
            Ok(produced) => {
                reservation
                    .measured_success_contribution()
                    .map_err(ErrorCodes::internal)?;
                let projected = projections.next().ok_or_else(|| {
                    ErrorCodes::internal(NativeProjectionError::MissingProjection {
                        namespace: held.namespace,
                    })
                })?;
                Outcome::Published(Box::new(NativeAnalysisMapping::result_prepared(
                    &produced, projected,
                )))
            }
            Err(cause) => Outcome::Refused(Box::new(
                reservation
                    .refusal
                    .complete(&cause, owner)
                    .map_err(|cause| RecomputeDiagnostic::map_operation(diagnostic, cause))?,
            )),
        };
        Ok(wire::NativeRecomputeResult {
            namespace_id: reservation.namespace_text,
            observed_revision: AnalysisRevisionMapping::revision(held.observed_revision).into(),
            outcome: Some(outcome),
            ..Default::default()
        })
    }
}
