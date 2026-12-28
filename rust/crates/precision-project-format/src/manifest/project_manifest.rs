use precision_binary_model::InputIdentity;
use precision_claims::{Policy, SelectedAnalysis, SelectedAnalysisSet};
use precision_resource_bounds::{ResourceBound, ResourceBounds};
use serde::{Deserialize, Serialize};

use super::ManifestMergeRecords;
use super::error::ManifestError;
use super::format_probe::FormatProbe;
use super::records::admit_manifest_records;
use crate::codec::{decode_record, encode_record};
use crate::constants::LINE_FEED;
use crate::version::FormatVersion;

/// Canonical project inputs, arbitration policy and explicitly selected analysis recipes.
///
/// The manifest is one canonical RFC 8785 record, like the lines of the entity files. Built with
/// [`ProjectManifest::builder`]; the format defaults to the current one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectManifest {
    format: FormatVersion,
    inputs: Vec<InputIdentity>,
    policy: Policy,
    #[serde(default, skip_serializing_if = "SelectedAnalysisSet::is_empty")]
    selected_analysis: SelectedAnalysisSet,
    #[serde(default, skip_serializing_if = "ManifestMergeRecords::is_empty")]
    merge_records: ManifestMergeRecords,
}

#[bon::bon]
impl ProjectManifest {
    /// Manifest with canonical inputs and checked recipe selections.
    #[builder(finish_fn = build)]
    pub fn new(
        #[builder(default = FormatVersion::current())] format: FormatVersion,
        #[builder(default)] mut inputs: Vec<InputIdentity>,
        #[builder(default)] policy: Policy,
        #[builder(default)] selected_analysis: SelectedAnalysisSet,
        #[builder(default)] merge_records: ManifestMergeRecords,
    ) -> Self {
        inputs.sort_unstable();
        inputs.dedup();
        Self {
            format,
            inputs,
            policy,
            selected_analysis,
            merge_records,
        }
    }
}

impl ProjectManifest {
    /// Side-free evidence retained separately from the effective manifest values.
    #[must_use]
    pub const fn merge_records(&self) -> &ManifestMergeRecords {
        &self.merge_records
    }

    /// Manifest retaining the supplied checked merge evidence.
    #[must_use]
    pub fn with_merge_records(self, merge_records: ManifestMergeRecords) -> Self {
        Self {
            merge_records,
            ..self
        }
    }

    /// Explicit recipe selection retained independently of derived outputs.
    #[must_use]
    pub fn selected_analysis(&self) -> &[SelectedAnalysis] {
        self.selected_analysis.selections()
    }

    /// The checked selected recipe view, one record per namespace.
    #[must_use]
    pub const fn selected_analysis_set(&self) -> &SelectedAnalysisSet {
        &self.selected_analysis
    }

    /// Manifest with the complete checked selected recipe view.
    #[must_use]
    pub fn with_selected_analysis(self, selected_analysis: SelectedAnalysisSet) -> Self {
        Self {
            selected_analysis,
            ..self
        }
    }

    /// Format version the project was written in.
    #[must_use]
    pub const fn format(&self) -> &FormatVersion {
        &self.format
    }

    /// Inputs the project analyses, sorted.
    #[must_use]
    pub fn inputs(&self) -> &[InputIdentity] {
        &self.inputs
    }

    /// Arbitration policy of the project.
    #[must_use]
    pub const fn policy(&self) -> &Policy {
        &self.policy
    }

    /// The manifest with `policy` as its arbitration policy.
    #[must_use]
    pub fn with_policy(self, policy: Policy) -> Self {
        Self { policy, ..self }
    }

    /// Preserve semantic content under an admitted forward format target.
    ///
    /// # Errors
    /// Unsupported source representations retain their typed format refusal.
    pub fn into_format(self, format: FormatVersion) -> Result<Self, ManifestError> {
        self.format.check_against(&format)?;
        Ok(Self { format, ..self })
    }

    /// The manifest that also analyses `input`; the inputs stay sorted and freed of duplicates.
    #[must_use]
    pub fn with_input(mut self, input: InputIdentity) -> Self {
        self.inputs.push(input);
        self.inputs.sort_unstable();
        self.inputs.dedup();
        self
    }

    /// The bytes of the manifest file: the canonical record and a line feed.
    ///
    /// # Errors
    ///
    /// [`ManifestError::Record`] when the manifest cannot be written as canonical JSON.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ManifestError> {
        let mut bytes = encode_record(self).map_err(ManifestError::Record)?;
        bytes.push(LINE_FEED);
        Ok(bytes)
    }

    /// Canonical bytes admitted against the file-size bound used by parsing.
    ///
    /// # Errors
    /// [`ManifestError::Bound`] when the file exceeds its budget, and canonical record errors.
    pub fn to_bytes_bounded(&self, bounds: &ResourceBounds) -> Result<Vec<u8>, ManifestError> {
        self.merge_records.admit(bounds)?;
        let bytes = self.to_bytes()?;
        bounds.check(
            ResourceBound::ProjectFileSize,
            u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        )?;
        Ok(bytes)
    }

    /// Reads a manifest, refusing a format this release does not read and anything the codec would not have written.
    ///
    /// The format is read first, so a manifest of a newer release is refused as such even when its other members are
    /// unknown to this release.
    ///
    /// # Errors
    ///
    /// [`ManifestError`] naming why the manifest is refused.
    pub fn parse(bytes: &[u8], bounds: &ResourceBounds) -> Result<Self, ManifestError> {
        Self::parse_for_version(bytes, bounds, &FormatVersion::current())
    }

    /// Read exact canonical bytes admitted by the declared release target.
    ///
    /// # Errors
    /// Format, canonical encoding and configured resource refusals stay typed.
    pub fn parse_for_version(
        bytes: &[u8],
        bounds: &ResourceBounds,
        supported: &FormatVersion,
    ) -> Result<Self, ManifestError> {
        bounds.check(ResourceBound::ProjectFileSize, bytes.len() as u64)?;
        let record = bytes
            .strip_suffix(&[LINE_FEED])
            .ok_or(ManifestError::MissingFinalNewline)?;
        let probe: FormatProbe =
            serde_json::from_slice(record).map_err(ManifestError::UnreadableFormat)?;
        probe.format.check_against(supported)?;
        admit_manifest_records(record, bounds)?;
        let manifest: Self = decode_record(record).map_err(ManifestError::Record)?;
        if manifest
            .inputs
            .windows(2)
            .any(|pair| pair.first() >= pair.get(1))
        {
            return Err(ManifestError::InputsNotCanonical);
        }
        Ok(manifest)
    }
}
