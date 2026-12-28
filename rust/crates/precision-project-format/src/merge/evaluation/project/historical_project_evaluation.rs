use precision_claims::ProducerVersion;
use precision_resource_bounds::ResourceBounds;
use precision_version_control::{RevisionId, VersionControl};

use crate::{
    HistoricalMergeError, HistoricalMergeInputs, MergeProvenance, MergeRecord, ProjectFile,
    ProjectMergeFindings,
};

/// Original historical claim/member findings with complete canonical review-input validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoricalProjectEvaluation {
    provenance: MergeProvenance,
    findings: ProjectMergeFindings,
}

impl HistoricalProjectEvaluation {
    /// Evaluates a real merge using all historical project paths and original metadata.
    /// Immutable review files are canonically validated; comparison subjects are claims and manifest members.
    ///
    /// # Errors
    /// Incomplete inputs, refused historical versions and findings admission retain their original typed causes.
    pub fn evaluate(
        version_control: &dyn VersionControl,
        revision: &RevisionId,
        product_version: &ProducerVersion,
        bounds: &ResourceBounds,
    ) -> Result<Self, HistoricalMergeError> {
        let inputs = HistoricalMergeInputs::load(version_control, revision)?;
        Self::from_inputs(version_control, &inputs, product_version, bounds)
    }

    pub(super) fn from_inputs(
        version_control: &dyn VersionControl,
        inputs: &HistoricalMergeInputs,
        product_version: &ProducerVersion,
        bounds: &ResourceBounds,
    ) -> Result<Self, HistoricalMergeError> {
        let revision = inputs.metadata().id();
        let has_manifest = inputs
            .files()
            .any(|(_, file)| file == ProjectFile::Manifest);
        let has_project = inputs.files().next().is_some()
            || inputs
                .ancestor_trees()
                .iter()
                .chain(inputs.parent_trees())
                .chain(std::iter::once(inputs.committed_tree()))
                .any(|tree| tree.root().is_some());
        if has_project && !has_manifest {
            return Err(HistoricalMergeError::ManifestAbsent {
                revision: revision.clone(),
            });
        }
        let metadata = inputs.metadata();
        let provenance = MergeProvenance::for_commit(metadata, product_version);
        let mut leaves = Vec::new();
        for (path, _) in inputs.files() {
            let versions = inputs.read_file(version_control, path, bounds)?;
            leaves.extend(versions.findings(&provenance, bounds).map_err(|source| {
                HistoricalMergeError::FileEvaluation {
                    revision: revision.clone(),
                    path: path.to_owned(),
                    source: Box::new(source).into(),
                }
            })?);
        }
        let findings = ProjectMergeFindings::new(
            inputs.parent_trees(),
            inputs.committed_tree(),
            leaves,
            &provenance,
            bounds,
        )
        .map_err(|source| HistoricalMergeError::ProjectFindings {
            revision: revision.clone(),
            source: Box::new(source).into(),
        })?;
        Ok(Self {
            provenance,
            findings,
        })
    }

    /// Exact original merge attribution and product recompute version, outside semantic record identity.
    #[must_use]
    pub const fn provenance(&self) -> &MergeProvenance {
        &self.provenance
    }

    /// Canonical per-subject findings, grouped on authentic scoped parent equality.
    #[must_use]
    pub fn records(&self) -> &[MergeRecord] {
        self.findings.records()
    }
}
