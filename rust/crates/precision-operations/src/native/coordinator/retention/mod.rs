use super::super::NativeProducerError;
use super::{InvocationObservation, InvocationState};
use precision_claims::NamespaceId;
use precision_pass_host::PassStop;
use precision_pass_host::{BudgetPayloadWriter, PassBudget, PassContext};
use precision_project_format::{CountSink, EmissionError, EmissionMode, emit_scoped_until};
use precision_wire_model::WireValue;
use std::collections::BTreeMap;
use std::ops::ControlFlow;

/// Charges entry count and pass memory; never applies the project record bound.
fn charge_retained<T: WireValue>(
    value: &T,
    budget: &mut PassBudget<'_>,
) -> Result<(), NativeProducerError> {
    let frame_bytes = size_of::<CountSink>()
        + size_of::<Option<PassStop>>()
        + size_of::<Result<(), EmissionError>>();
    budget.check_payload(frame_bytes)?;
    let context = budget.context();
    let mut stopped = None;
    let mut counted = CountSink::default();
    let emitted =
        emit_scoped_until(
            value,
            EmissionMode::Identity,
            &mut counted,
            &mut || match context.checkpoint() {
                Ok(()) => ControlFlow::Continue(()),
                Err(cause) => {
                    stopped = Some(cause);
                    ControlFlow::Break(())
                }
            },
        );
    if let Some(cause) = stopped {
        return Err(cause.into());
    }
    emitted?;
    budget.charge::<T>(0)?;
    budget.reserve_payload(counted.count())?;
    Ok(())
}

/// Charges logical page retention by canonical identity length without capturing or copying serialized values.
pub(crate) fn admit_page<'a, T: WireValue>(
    items: &[T],
    context: &'a PassContext,
) -> Result<PassBudget<'a>, NativeProducerError> {
    let mut budget = PassBudget::new(context);
    for item in items {
        charge_retained(item, &mut budget)?;
    }
    budget.checkpoint().map_err(NativeProducerError::from)?;
    Ok(budget)
}

pub(crate) fn charge_observation(
    observation: &InvocationObservation,
    budget: &mut PassBudget<'_>,
) -> Result<(), NativeProducerError> {
    budget.charge::<InvocationObservation>(0)?;
    if let InvocationState::Refused { cause } = &observation.state {
        budget.charge::<crate::OperationError>(0)?;
        let mut writer = BudgetPayloadWriter::new(budget);
        if let Err(source) = std::fmt::write(&mut writer, format_args!("{cause:?}")) {
            return Err(writer.take_failure().map_or_else(
                || NativeProducerError::DiagnosticFormat(source),
                NativeProducerError::from,
            ));
        }
    }
    Ok(())
}

pub(crate) fn admit_observations(
    observations: &BTreeMap<NamespaceId, InvocationObservation>,
    replacement: &InvocationObservation,
    context: &PassContext,
) -> Result<(), NativeProducerError> {
    let mut budget = PassBudget::new(context);
    for observation in observations
        .values()
        .filter(|held| held.namespace != replacement.namespace)
    {
        charge_observation(observation, &mut budget)?;
    }
    charge_observation(replacement, &mut budget)
}

#[cfg(test)]
mod tests;
