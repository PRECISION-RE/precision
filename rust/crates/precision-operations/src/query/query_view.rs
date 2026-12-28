use std::sync::{Arc, OnceLock};

use precision_claims::Resolution;
use precision_decoder::Decoder;
use precision_journal::{AnalysisRevision, ArbitrationSnapshot};
use precision_loader::LoadedImage;
use precision_pass_host::{PassBudget, PassStop};

use super::QueryReport;
use super::overlay::ClaimOverlay;
use crate::LoadedInput;

/// The stored report, the image and the analysis view one query answers from.
#[derive(Debug, Clone, bon::Builder)]
pub struct QueryView {
    report: Arc<QueryReport>,
    input: Arc<LoadedInput>,
    snapshot: Arc<ArbitrationSnapshot>,
    /// The primary decoder, which the report was made with.
    decoder: Arc<dyn Decoder>,
    /// The effective facts of `snapshot`, resolved by the first read of the view that needs them.
    #[builder(skip)]
    resolved: OnceLock<Resolution>,
}

impl QueryView {
    /// The stored report, shared with every query of the same stored bytes.
    #[must_use]
    pub const fn report(&self) -> &Arc<QueryReport> {
        &self.report
    }

    /// The image the report was made from.
    #[must_use]
    pub fn image(&self) -> &LoadedImage {
        self.input.image()
    }

    /// The analysis view the report was found under.
    #[must_use]
    pub fn revision(&self) -> AnalysisRevision {
        self.snapshot.revision()
    }

    pub(super) fn bytes(&self) -> &[u8] {
        self.input.bytes()
    }

    pub(super) fn decoder(&self) -> &dyn Decoder {
        self.decoder.as_ref()
    }

    /// The effective facts of this view, from the resolver every fact read shares.
    ///
    /// They are resolved once for the view, under the budget of the first read that needs them.
    pub(super) fn resolution(&self, budget: &PassBudget<'_>) -> Result<&Resolution, PassStop> {
        if let Some(resolution) = self.resolved.get() {
            return Ok(resolution);
        }
        let resolution = self
            .snapshot
            .resolution_checked(&mut || budget.checkpoint())?;
        Ok(self.resolved.get_or_init(|| resolution))
    }

    /// What the effective facts of this view state about the input's references and functions.
    pub(super) fn overlay(&self, budget: &PassBudget<'_>) -> Result<ClaimOverlay, PassStop> {
        ClaimOverlay::new(
            self.resolution(budget)?,
            self.snapshot.manifest().policy(),
            self.snapshot.borrowed_current_claims(),
            self.image().identity(),
            self.image(),
            budget,
        )
    }
}
