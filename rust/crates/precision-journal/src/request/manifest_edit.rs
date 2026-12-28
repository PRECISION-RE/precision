use precision_binary_model::InputIdentity;
use precision_claims::{Policy, PolicyError, PolicyOverride, SourceActivationOverride};
use precision_project_format::ProjectManifest;

/// One edit of the project manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestEdit {
    /// Explicit checked selected recipe view.
    SetSelectedAnalysis(precision_claims::SelectedAnalysisSet),
    /// Replaces the arbitration policy of the project.
    SetPolicy(Box<Policy>),
    /// Retains one attributed override against the current transactional policy.
    OverridePolicy(Box<PolicyOverride>),
    /// Retains one source activation control against the current transactional policy.
    OverrideSourceActivation(Box<SourceActivationOverride>),
    /// Adds an input to the inputs the project analyses; an input already there changes nothing.
    AddInput(InputIdentity),
}

impl ManifestEdit {
    /// Attributed canonical configuration selecting these exact recipes.
    #[must_use]
    pub fn set_selected_analysis(selections: precision_claims::SelectedAnalysisSet) -> Self {
        Self::SetSelectedAnalysis(selections)
    }

    /// The edit that replaces the arbitration policy with `policy`.
    #[must_use]
    pub fn set_policy(policy: Policy) -> Self {
        Self::SetPolicy(Box::new(policy))
    }

    /// Retains an override without replacing unrelated policy decisions.
    #[must_use]
    pub fn override_policy(entry: PolicyOverride) -> Self {
        Self::OverridePolicy(Box::new(entry))
    }

    /// Retains a source control without replacing unrelated policy decisions.
    #[must_use]
    pub fn override_source_activation(entry: SourceActivationOverride) -> Self {
        Self::OverrideSourceActivation(Box::new(entry))
    }

    /// The edit that adds `input` to the inputs of the project.
    #[must_use]
    pub const fn add_input(input: InputIdentity) -> Self {
        Self::AddInput(input)
    }

    /// The manifest `manifest` after the edit.
    pub(crate) fn applied_to(
        &self,
        manifest: ProjectManifest,
    ) -> Result<ProjectManifest, PolicyError> {
        Ok(match self {
            Self::SetSelectedAnalysis(selections) => {
                manifest.with_selected_analysis(selections.clone())
            }
            Self::SetPolicy(policy) => manifest.with_policy((**policy).clone()),
            Self::OverridePolicy(entry) => {
                let policy = manifest.policy().clone().with_override((**entry).clone())?;
                manifest.with_policy(policy)
            }
            Self::OverrideSourceActivation(entry) => {
                let policy = manifest
                    .policy()
                    .clone()
                    .with_source_override((**entry).clone());
                manifest.with_policy(policy)
            }
            Self::AddInput(input) => manifest.with_input(*input),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ManifestEdit;
    use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackingLevel};
    use precision_claims::{
        SourceActivation, SourceActivationOverride, SourceClass, SourceSelector,
    };
    use precision_project_format::ProjectManifest;

    #[test]
    fn source_control_edits_retain_the_original_entry_and_repeat_without_growth() {
        let record = AttributionRecord::builder()
            .client(ClientName::new("cli").unwrap())
            .author(AuthorName::new("reviewer").unwrap())
            .build();
        let entry = SourceActivationOverride::builder()
            .selector(
                SourceSelector::builder()
                    .source(SourceClass::DebugInformation)
                    .build(),
            )
            .activation(SourceActivation::Disabled)
            .decided_by(TrackingLevel::Complete.project(&record))
            .build();
        let edit = ManifestEdit::override_source_activation(entry.clone());
        assert_eq!(
            edit,
            ManifestEdit::OverrideSourceActivation(Box::new(entry.clone()))
        );
        let manifest = ProjectManifest::builder().build();
        let changed = edit.applied_to(manifest.clone()).unwrap();
        assert_eq!(changed.policy().source_overrides(), &[entry]);
        assert_eq!(changed.inputs(), manifest.inputs());
        assert_eq!(edit.applied_to(changed.clone()).unwrap(), changed);
    }
}
