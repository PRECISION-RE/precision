use crate::{NativeProducerError, OperationError};
use precision_binary_model::{ImageStage, InputIdentity};
use precision_claims::{FactKind, ReadSelector, SelectedAnalysis};
use precision_journal::ArbitrationSnapshot;
use precision_pass_host::PassBudget;
use std::ops::ControlFlow;

pub(super) fn scheduling_witness(
    snapshot: &ArbitrationSnapshot,
    selection: &SelectedAnalysis,
    budget: &mut PassBudget<'_>,
) -> Result<ControlFlow<(), InputIdentity>, OperationError> {
    let context = budget.context();
    let memory = precision_resource_bounds::ScopedMemory::new(context);
    let _selector_frame = memory
        .reserve(size_of::<ReadSelector>() as u64)
        .map_err(precision_pass_host::PassStop::from)
        .map_err(NativeProducerError::from)?;
    let mut selectors =
        crate::ReadSelectors::new(&memory, budget).map_err(NativeProducerError::from)?;
    let ControlFlow::Continue(reads) = snapshot.namespace_reads(selection.namespace)? else {
        return Ok(ControlFlow::Break(()));
    };
    if let Some(reads) = reads {
        for read in reads.observations() {
            selectors
                .insert(read.selector().clone(), budget)
                .map_err(NativeProducerError::from)?;
        }
    }
    selectors
        .insert(
            ReadSelector::Enumeration {
                input: Some(selection.request.input),
                stage: Some(ImageStage::FileImage),
                kind: FactKind::NoReturn,
            },
            budget,
        )
        .map_err(NativeProducerError::from)?;
    Ok(snapshot.scheduling_witness(selection, selectors.as_slice(), context)?)
}
