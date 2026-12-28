use super::{BuildProvenance, BuildTarget, ProvenanceRefusal};
use crate::constants::{ARTIFACT_NAMESPACE, LINUX_TARGET, WINDOWS_TARGET};
use precision_bounded_text::TextValueError;
use precision_reproducibility::ArtifactIdentity;
use serde::{Deserialize, Serialize};

/// Identity returned by the executing application and consumed by its actual analysis composition.
#[derive(Debug, Clone, PartialEq, Eq, bon::Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildIdentity {
    /// Actual application compiler target.
    pub target: BuildTarget,
    /// Compiled transaction eligibility.
    pub provenance: BuildProvenance,
}
impl BuildIdentity {
    /// Resolves compiled values without consulting the runtime environment, pathname or sidecar.
    ///
    /// # Errors
    ///
    /// Invalid compiler target text.
    pub fn from_compiled(marker: &str, target: &str) -> Result<Self, TextValueError> {
        let provenance = if !matches!(target, WINDOWS_TARGET | LINUX_TARGET) {
            BuildProvenance::Unavailable(ProvenanceRefusal::UnsupportedTarget)
        } else if marker.is_empty() {
            BuildProvenance::Unavailable(ProvenanceRefusal::AbsentInput)
        } else {
            match marker.parse() {
                Ok(instance) => BuildProvenance::Complete(instance),
                Err(error) => {
                    BuildProvenance::Unavailable(ProvenanceRefusal::MalformedInput(error))
                }
            }
        };
        Ok(Self::builder()
            .target(BuildTarget::new(target)?)
            .provenance(provenance)
            .build())
    }
    /// Complete executed artifact discriminator, absent for unqualified ordinary builds.
    ///
    /// # Errors
    ///
    /// Shared artifact text admission refusal.
    pub fn artifact(&self) -> Result<Option<ArtifactIdentity>, TextValueError> {
        match self.provenance {
            BuildProvenance::Complete(instance) => {
                ArtifactIdentity::new(format!("{ARTIFACT_NAMESPACE}:{instance}")).map(Some)
            }
            BuildProvenance::Unavailable(_) => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complete_and_incomplete_compiled_builds_are_distinct_and_copy_stable() {
        let marker = "ab".repeat(crate::constants::BUILD_INSTANCE_BYTES);
        let complete = BuildIdentity::from_compiled(&marker, WINDOWS_TARGET).unwrap();
        assert!(complete.artifact().unwrap().is_some());
        assert_eq!(
            BuildIdentity::from_compiled(&marker, WINDOWS_TARGET).unwrap(),
            complete
        );
        assert!(matches!(
            BuildIdentity::from_compiled("", WINDOWS_TARGET)
                .unwrap()
                .provenance,
            BuildProvenance::Unavailable(ProvenanceRefusal::AbsentInput)
        ));
        assert!(matches!(
            BuildIdentity::from_compiled("bad", WINDOWS_TARGET)
                .unwrap()
                .provenance,
            BuildProvenance::Unavailable(ProvenanceRefusal::MalformedInput(_))
        ));
        assert!(matches!(
            BuildIdentity::from_compiled(&marker, "unknown-target")
                .unwrap()
                .provenance,
            BuildProvenance::Unavailable(ProvenanceRefusal::UnsupportedTarget)
        ));
        assert_eq!(
            serde_json::from_slice::<BuildIdentity>(&serde_json::to_vec(&complete).unwrap())
                .unwrap(),
            complete
        );
    }
}
