//! A page needs the witness of the effective no-return set, never an old set of decisions.

use precision_binary_model::InputIdentity;
use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::ScopedMemory;
use precision_store::Store;

use super::StoredReportRequest;
use crate::{AnalysisRevision, Journal, JournalError};

/// One fixed-size entry per open journal. No report, claim or resolved graph survives in it.
#[derive(Clone, Copy)]
pub(in crate::service) struct ReportWitness {
    revision: AnalysisRevision,
    input: InputIdentity,
    mapping: InputIdentity,
    witness: InputIdentity,
}

impl ReportWitness {
    fn answers(
        &self,
        revision: AnalysisRevision,
        input: InputIdentity,
        mapping: InputIdentity,
    ) -> bool {
        self.revision == revision && self.input == input && self.mapping == mapping
    }
}

impl<S: Store> Journal<S> {
    /// Reuse only the fact witness. The caller still checks providers, request, stamp and held content.
    pub(super) fn report_return_witness(
        &self,
        request: StoredReportRequest<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<(InputIdentity, Option<ReportWitness>), PassStop> {
        budget.checkpoint()?;
        let snapshot = request.snapshot;
        if !snapshot.belongs_to(self.instance) {
            return Err(PassStop::failed(JournalError::NativeSnapshotMismatch));
        }
        let revision = snapshot.revision();
        let image = request.loaded.image();
        let input = image.identity();
        let mapping = match precision_static_analysis::mapping_identity(image.mapping()) {
            Ok(mapping) => Some(mapping),
            Err(cause) => {
                tracing::debug!(%cause, "the image mapping cannot key a reusable return witness");
                None
            }
        };
        if let Some(mapping) = mapping
            && let Some(held) = request.held.filter(|held| held.belongs_to(self.instance))
        {
            // Release the cache lock before checking the clock or resolving claims.
            let previous = *Self::lock(&self.report_witness);
            if let Some(hit) = previous.filter(|entry| entry.answers(revision, input, mapping))
                && held.key().witness() == hit.witness
            {
                budget.checkpoint()?;
                tracing::trace!(%input, "reused the return witness of the current analysis view");
                return Ok((hit.witness, None));
            }
        }

        let memory = ScopedMemory::new(budget.context());
        let (analysis, _facts) =
            self.native_analysis_input(snapshot, request.loaded, &memory, budget)?;
        let witness = analysis.return_witness();
        budget.checkpoint()?;
        let learned = mapping.map(|mapping| ReportWitness {
            revision,
            input,
            mapping,
            witness,
        });
        Ok((witness, learned))
    }
}
