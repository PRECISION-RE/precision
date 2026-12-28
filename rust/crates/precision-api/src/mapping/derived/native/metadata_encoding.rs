use connectrpc::ConnectError;
use precision_contract::precision::analysis::v1 as wire;
use precision_operations::{NativeProducerError, OperationError};
use precision_pass_host::PassBudget;

use super::reply_encoding::NativeReplyEncoding;
use super::reply_output::NativeReplyOutput;
use super::report_encoding_work::ReportEncodingWork;
use crate::mapping::response::{EncodedResponse, ResponseEncoding};

/// Preencodes one fitted namespace page under its original account.
pub(super) fn encode(
    response: &wire::ListNativeNamespacesResponse,
    encoding: ResponseEncoding,
    budget: &mut PassBudget<'_>,
) -> Result<EncodedResponse<wire::ListNativeNamespacesResponse>, ConnectError> {
    let work = measure_work(response, budget).map_err(crate::ErrorCodes::of)?;
    let length = work
        .owned_length(response, encoding, budget)
        .map_err(crate::ErrorCodes::of)?;
    let mut output = NativeReplyOutput::default();
    output
        .reserve(length, budget)
        .map_err(crate::ErrorCodes::of)?;
    NativeReplyOutput::reserve_completion::<wire::ListNativeNamespacesResponse>(encoding, budget)
        .map_err(crate::ErrorCodes::of)?;
    let mut encoder = NativeReplyEncoding::default();
    encoder
        .reserve_final(work, encoding, budget)
        .map_err(crate::ErrorCodes::of)?;
    let written = encoder.emit(response, encoding, output.as_mut_slice(), length)?;
    Ok(EncodedResponse::new(output.finish(written), encoding))
}

pub(super) fn measure_work(
    response: &wire::ListNativeNamespacesResponse,
    budget: &mut PassBudget<'_>,
) -> Result<ReportEncodingWork, OperationError> {
    let mut work = ReportEncodingWork::default();
    let mut checkpoint = || budget.charge_entries(1);
    if response.revision.is_set() {
        work.message_slot(&mut checkpoint)
            .map_err(ReportEncodingWork::failure)?;
        if response.revision.canonical != 0 {
            work.unsigned(response.revision.canonical, &mut checkpoint)
                .map_err(ReportEncodingWork::failure)?;
        }
        if response.revision.derived != 0 {
            work.unsigned(response.revision.derived, &mut checkpoint)
                .map_err(ReportEncodingWork::failure)?;
        }
    }
    for refusal in &response.refusals {
        work.message_slot(&mut checkpoint)
            .map_err(ReportEncodingWork::failure)?;
        if refusal.limit != 0 {
            work.unsigned(refusal.limit, &mut checkpoint)
                .map_err(ReportEncodingWork::failure)?;
        }
        if refusal.attempted != 0 {
            work.unsigned(refusal.attempted, &mut checkpoint)
                .map_err(ReportEncodingWork::failure)?;
        }
    }
    for summary in &response.namespaces {
        work.message_slot(&mut checkpoint)
            .map_err(ReportEncodingWork::failure)?;
        add_summary(&mut work, summary, &mut checkpoint)?;
    }
    budget.checkpoint().map_err(NativeProducerError::from)?;
    Ok(work)
}

pub(super) fn summary_work(
    summary: &wire::NativeNamespaceSummary,
    budget: &mut PassBudget<'_>,
) -> Result<ReportEncodingWork, OperationError> {
    let mut work = ReportEncodingWork::default();
    let mut checkpoint = || budget.charge_entries(1);
    add_summary(&mut work, summary, &mut checkpoint)?;
    budget.checkpoint().map_err(NativeProducerError::from)?;
    Ok(work)
}

pub(super) fn refusal_work(
    refusal: &precision_contract::precision::pagination::v1::PageRefusal,
    budget: &mut PassBudget<'_>,
) -> Result<ReportEncodingWork, OperationError> {
    let mut work = ReportEncodingWork::default();
    let mut checkpoint = || budget.charge_entries(1);
    if refusal.limit != 0 {
        work.unsigned(refusal.limit, &mut checkpoint)
            .map_err(ReportEncodingWork::failure)?;
    }
    if refusal.attempted != 0 {
        work.unsigned(refusal.attempted, &mut checkpoint)
            .map_err(ReportEncodingWork::failure)?;
    }
    budget.checkpoint().map_err(NativeProducerError::from)?;
    Ok(work)
}

#[expect(
    clippy::too_many_lines,
    reason = "one walk of the summary, field by field in its own shape, so that no field is counted twice"
)]
fn add_summary(
    work: &mut ReportEncodingWork,
    summary: &wire::NativeNamespaceSummary,
    checkpoint: &mut dyn FnMut() -> Result<(), precision_pass_host::PassStop>,
) -> Result<(), OperationError> {
    if summary.state.is_set() {
        work.message_slot(checkpoint)
            .map_err(ReportEncodingWork::failure)?;
        if let Some(wire::native_namespace_state::State::Pending(pending)) = &summary.state.state {
            use wire::native_pending_cause::Cause;
            work.message_slot(checkpoint)
                .map_err(ReportEncodingWork::failure)?;
            match &pending.cause {
                Some(
                    Cause::UnavailableProducer(_)
                    | Cause::Cycle(_)
                    | Cause::Drift(_)
                    | Cause::BaselineUnavailable(_),
                ) => work
                    .message_slot(checkpoint)
                    .map_err(ReportEncodingWork::failure)?,
                Some(Cause::RetentionBound(hold)) => {
                    work.message_slot(checkpoint)
                        .map_err(ReportEncodingWork::failure)?;
                    if hold.limit != 0 {
                        work.unsigned(hold.limit, checkpoint)
                            .map_err(ReportEncodingWork::failure)?;
                    }
                    if hold.measure != 0 {
                        work.unsigned(hold.measure, checkpoint)
                            .map_err(ReportEncodingWork::failure)?;
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(wire::native_namespace_summary::Availability::Available(production)) =
        &summary.availability
    {
        work.message_slot(checkpoint)
            .map_err(ReportEncodingWork::failure)?;
        for value in [
            production.claim_rows,
            production.read_rows,
            production.reference_rows,
            production.return_read_rows,
            production.return_query_rows,
            production.refusal_rows,
            production.bytes,
        ] {
            if value != 0 {
                work.unsigned(value, checkpoint)
                    .map_err(ReportEncodingWork::failure)?;
            }
        }
        if production.read_revision.is_set() {
            work.message_slot(checkpoint)
                .map_err(ReportEncodingWork::failure)?;
            if production.read_revision.canonical != 0 {
                work.unsigned(production.read_revision.canonical, checkpoint)
                    .map_err(ReportEncodingWork::failure)?;
            }
            if production.read_revision.derived != 0 {
                work.unsigned(production.read_revision.derived, checkpoint)
                    .map_err(ReportEncodingWork::failure)?;
            }
        }
        if production.producing_resources.is_set() {
            work.message_slot(checkpoint)
                .map_err(ReportEncodingWork::failure)?;
            for limit in &production.producing_resources.bounds {
                work.message_slot(checkpoint)
                    .map_err(ReportEncodingWork::failure)?;
                if limit.limit != 0 {
                    work.unsigned(limit.limit, checkpoint)
                        .map_err(ReportEncodingWork::failure)?;
                }
            }
        }
        if production.recipe.is_set() {
            work.message_slot(checkpoint)
                .map_err(ReportEncodingWork::failure)?;
            let recipe = &production.recipe;
            if recipe.identity.is_set() {
                work.message_slot(checkpoint)
                    .map_err(ReportEncodingWork::failure)?;
                if recipe.identity.producer.is_set() {
                    work.message_slot(checkpoint)
                        .map_err(ReportEncodingWork::failure)?;
                }
            }
            if recipe.request.is_set() {
                work.message_slot(checkpoint)
                    .map_err(ReportEncodingWork::failure)?;
                if recipe.request.producer.is_set() {
                    work.message_slot(checkpoint)
                        .map_err(ReportEncodingWork::failure)?;
                }
                for entry in &recipe.request.entry_points {
                    work.unsigned(*entry, checkpoint)
                        .map_err(ReportEncodingWork::failure)?;
                }
            }
            for provider in [&recipe.load_origin, &recipe.decoder, &recipe.metadata] {
                if provider.is_set() {
                    work.message_slot(checkpoint)
                        .map_err(ReportEncodingWork::failure)?;
                }
            }
            for limit in &recipe.bounds {
                work.message_slot(checkpoint)
                    .map_err(ReportEncodingWork::failure)?;
                if limit.limit != 0 {
                    work.unsigned(limit.limit, checkpoint)
                        .map_err(ReportEncodingWork::failure)?;
                }
            }
            for scope in &recipe.scope {
                work.message_slot(checkpoint)
                    .map_err(ReportEncodingWork::failure)?;
                if scope.scope.is_some() {
                    work.message_slot(checkpoint)
                        .map_err(ReportEncodingWork::failure)?;
                }
            }
        }
    }
    Ok(())
}
