use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_disassembly::{
    DecoderComparisonPass, InstructionLine, LINEAR_DISASSEMBLY_PASS_NAME, LinearDisassembly,
};
use precision_pass_host::{Pass, PassBudget, PassIdentity, PassStop, PassTrigger};
use precision_store::Store;
use precision_version_control::VersionControl;
use std::ops::ControlFlow;

use super::Operations;
use crate::constants::COMPARE_DECODERS_PASS_NAME;
use crate::error::OperationError;
use crate::results::{DecoderComparisonResult, LinearDisassemblyResult};

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// One page of the linear disassembly of the section called `section` of `input`, through the primary decoder:
    /// at most `limit` instructions above `after`.
    ///
    /// The sweep of the page runs as a pass of the pass host and costs what its instructions cost, whatever the size
    /// of the section.
    /// An `after` outside the code of the section gives no instruction.
    ///
    /// # Errors
    ///
    /// [`OperationError`] when the input is not loaded, has no such section, or the pass fails or is refused.
    pub fn disassemble_linear(
        &self,
        input: InputIdentity,
        section: &str,
        after: Option<VirtualAddress>,
        limit: usize,
    ) -> Result<ControlFlow<(), LinearDisassemblyResult>, OperationError> {
        let ControlFlow::Continue(loaded) = self.image(input)? else {
            return Ok(ControlFlow::Break(()));
        };
        let code = loaded.section_code(section)?;
        let start = code.start();
        let offset = after.map_or(Some(0), |after| after.get().checked_sub(start.get()));
        let bytes = offset
            .and_then(|offset| usize::try_from(offset).ok())
            .and_then(|offset| code.bytes().get(offset..))
            .unwrap_or_default();
        // The instruction at `after` is swept again to reach the one that follows it.
        let repeated = usize::from(after.is_some());
        let pass = LinearDisassembly::builder()
            .identity(PassIdentity::built_in(LINEAR_DISASSEMBLY_PASS_NAME)?)
            .decoder(self.parts.primary_decoder())
            .bytes(bytes)
            .start(after.unwrap_or(start))
            .limit(limit.saturating_add(repeated))
            .build()?;
        let output = self
            .host
            .run_with(&pass, PassTrigger::Requested, |context| {
                let ControlFlow::Continue(swept) = pass.run(context)? else {
                    return Ok(ControlFlow::Break(()));
                };
                let mut budget = PassBudget::new(context);
                let mut rest = bytes;
                let mut lines = Vec::new();
                for (position, entry) in swept.entries().iter().enumerate() {
                    if position >= repeated {
                        lines.push(InstructionLine::new(entry, rest, &mut budget)?);
                    }
                    rest = rest.get(usize::from(entry.length())..).unwrap_or_default();
                }
                budget.checkpoint()?;
                Ok(ControlFlow::Continue(
                    LinearDisassemblyResult::builder()
                        .start(start)
                        .byte_count(code.bytes().len() as u64)
                        .lines(lines)
                        .build(),
                ))
            })?;
        Ok(output.map_continue(precision_pass_host::PassReport::into_output))
    }

    /// Compares the two decoders over the section called `section` of `input`.
    ///
    /// The primary decoder sweeps the code and the secondary reads at each instruction start; every disagreement
    /// on the length or the mnemonic is listed with its bytes and the class of its explanation.
    ///
    /// # Errors
    ///
    /// [`OperationError`] when the input is not loaded, has no such section, or the pass fails or is refused.
    pub fn compare_decoders(
        &self,
        input: InputIdentity,
        section: &str,
    ) -> Result<ControlFlow<(), DecoderComparisonResult>, OperationError> {
        self.compare_decoders_with(input, section, |comparison, _budget| Ok(comparison))
    }

    /// Compares decoders and projects the complete output under one cumulative budget and deadline.
    ///
    /// The projection admits its retained storage through `budget` before allocation.
    /// Record clearing and final deadline acceptance follow projection.
    ///
    /// # Errors
    ///
    /// [`OperationError`] retains input, section, pass and projection refusals.
    pub fn compare_decoders_with<O>(
        &self,
        input: InputIdentity,
        section: &str,
        project: impl FnOnce(DecoderComparisonResult, &mut PassBudget<'_>) -> Result<O, PassStop>,
    ) -> Result<ControlFlow<(), O>, OperationError> {
        let ControlFlow::Continue(loaded) = self.image(input)? else {
            return Ok(ControlFlow::Break(()));
        };
        let code = loaded.section_code(section)?;
        let pass = DecoderComparisonPass::builder()
            .identity(PassIdentity::built_in(COMPARE_DECODERS_PASS_NAME)?)
            .primary(self.parts.primary_decoder())
            .secondary(self.parts.secondary_decoder())
            .bytes(code.bytes())
            .start(code.start())
            .build()?;
        let output = self
            .host
            .run_with(&pass, PassTrigger::Requested, |context| {
                let mut budget = PassBudget::new(context);
                let report = pass.run_budgeted(&mut budget)?;
                budget.charge_payload(size_of::<DecoderComparisonResult>())?;
                let primary = self.parts.primary_decoder().name();
                let secondary = self.parts.secondary_decoder().name();
                budget.charge_payload(primary.len())?;
                budget.charge_payload(secondary.len())?;
                let comparison = DecoderComparisonResult::builder()
                    .primary_decoder(primary.to_owned())
                    .secondary_decoder(secondary.to_owned())
                    .report(report)
                    .build();
                let projected = project(comparison, &mut budget)?;
                budget.checkpoint()?;
                Ok(ControlFlow::Continue(projected))
            })?;
        Ok(output.map_continue(precision_pass_host::PassReport::into_output))
    }
}
