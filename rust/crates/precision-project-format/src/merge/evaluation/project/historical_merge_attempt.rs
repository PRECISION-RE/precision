use precision_claims::ProducerVersion;
use precision_resource_bounds::ResourceBounds;
use precision_version_control::{RevisionId, VersionControl};

use super::{
    HistoricalMergeAttemptError, HistoricalMergeNotEvaluable, HistoricalProjectEvaluation,
};
use crate::constants::MIN_EVALUATED_MERGE_PARENTS;
use crate::merge::evaluation::history::historical_metadata::read_metadata;
use crate::{HistoricalMergeError, HistoricalMergeInputs, MergeProvenance};

/// A complete historical comparison or an explicitly non-certifying refusal.
#[derive(Debug)]
pub enum HistoricalMergeAttempt {
    /// Every historical path was admitted and evaluated.
    Evaluated(HistoricalProjectEvaluation),
    /// Canonical refusal evidence and the complete original runtime cause.
    NotEvaluable(HistoricalMergeNotEvaluable),
}

#[bon::bon]
impl HistoricalMergeAttempt {
    /// Reads original metadata once and preserves post-metadata failures as bounded refusal records.
    /// Unavailable metadata never produces invented original parent or signature facts.
    ///
    /// # Errors
    /// Metadata refusal or refusal-record admission retains every original typed cause.
    #[builder(finish_fn = evaluate)]
    pub fn new(
        version_control: &dyn VersionControl,
        revision: &RevisionId,
        product_version: &ProducerVersion,
        bounds: &ResourceBounds,
    ) -> Result<Self, HistoricalMergeAttemptError> {
        let metadata = read_metadata(version_control, revision)?;
        if metadata.parents().len() < MIN_EVALUATED_MERGE_PARENTS {
            return Err(HistoricalMergeError::NotMerge {
                revision: revision.clone(),
                parents: metadata.parents().len(),
            }
            .into());
        }
        let provenance = MergeProvenance::for_commit(&metadata, product_version);
        let result =
            HistoricalMergeInputs::from_metadata(version_control, metadata).and_then(|inputs| {
                HistoricalProjectEvaluation::from_inputs(
                    version_control,
                    &inputs,
                    product_version,
                    bounds,
                )
            });
        match result {
            Ok(evaluation) => Ok(Self::Evaluated(evaluation)),
            Err(error) => HistoricalMergeNotEvaluable::for_error(&provenance, error, bounds)
                .map(Self::NotEvaluable),
        }
    }
}
