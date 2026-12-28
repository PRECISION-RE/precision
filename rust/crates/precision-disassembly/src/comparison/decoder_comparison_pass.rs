use precision_binary_model::VirtualAddress;
use precision_decoder::Decoder;
use precision_pass_host::{Pass, PassBudget, PassContext, PassIdentity, PassStop};

use super::comparison_report::ComparisonReport;
use super::decoder_comparison::DecoderComparison;
use super::{DecoderVerdict, Disagreement};
use crate::sweep::{DEADLINE_CHECK_INTERVAL, SweepError};

/// The pass that compares two decoders over a run of bytes and keeps every disagreement.
///
/// Checks its deadline every `DEADLINE_CHECK_INTERVAL` positions.
/// Admits retained disagreement records and payload under one cumulative logical budget.
#[derive(Debug)]
pub struct DecoderComparisonPass<'a> {
    identity: PassIdentity,
    comparison: DecoderComparison<'a>,
}

#[bon::bon]
impl<'a> DecoderComparisonPass<'a> {
    /// The pass `identity` that compares `primary` and `secondary` over `bytes`, the first of which sits at `start`.
    ///
    /// # Errors
    ///
    /// [`SweepError::RangeOverflowsAddressSpace`] when the addresses of the bytes pass the 64-bit space.
    #[builder]
    pub fn new(
        identity: PassIdentity,
        primary: &'a dyn Decoder,
        secondary: &'a dyn Decoder,
        bytes: &'a [u8],
        start: VirtualAddress,
    ) -> Result<Self, SweepError> {
        Ok(Self {
            identity,
            comparison: DecoderComparison::builder()
                .primary(primary)
                .secondary(secondary)
                .bytes(bytes)
                .start(start)
                .build()?,
        })
    }

    /// Compares under the cumulative budget of the complete consuming operation.
    ///
    /// # Errors
    ///
    /// [`PassStop`] when the shared deadline or retained output bounds are exhausted.
    pub fn run_budgeted(&self, budget: &mut PassBudget<'_>) -> Result<ComparisonReport, PassStop> {
        let mut disagreements = Vec::new();
        let mut positions = 0_u64;
        for position in self.comparison.clone() {
            positions += 1;
            if positions.is_multiple_of(DEADLINE_CHECK_INTERVAL) {
                budget.checkpoint()?;
            }
            if let Some(disagreement) = position.into_disagreement() {
                budget.charge::<Disagreement>(disagreement.bytes().len())?;
                for verdict in [disagreement.primary(), disagreement.secondary()] {
                    if let DecoderVerdict::Decoded { mnemonic, .. } = verdict {
                        budget.charge_payload(mnemonic.as_str().len())?;
                    }
                }
                disagreements.push(disagreement);
            }
        }
        Ok(ComparisonReport::builder()
            .positions(positions)
            .disagreements(disagreements)
            .build())
    }
}

impl Pass for DecoderComparisonPass<'_> {
    type Output = ComparisonReport;

    fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        PassBudget::resource_declarations()
    }

    fn run(
        &self,
        context: &PassContext,
    ) -> Result<std::ops::ControlFlow<(), ComparisonReport>, PassStop> {
        self.run_budgeted(&mut PassBudget::new(context))
            .map(std::ops::ControlFlow::Continue)
    }
}
