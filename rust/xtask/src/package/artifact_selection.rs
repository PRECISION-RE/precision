use cargo_metadata::{Artifact, Message, PackageId, Target};
use std::path::Path;

use super::{PackageError, compiler_messages::compiler_messages};

#[derive(Debug, bon::Builder)]
pub(super) struct ArtifactSelection<'a> {
    package_id: &'a PackageId,
    manifest_path: &'a Path,
    target: &'a Target,
    features: &'a [String],
}

impl ArtifactSelection<'_> {
    pub(super) fn select(&self, stdout: &[u8]) -> Result<Artifact, PackageError> {
        let mut selected = None;
        let mut finished = false;
        for message in compiler_messages(stdout)? {
            finished = matches!(&message, Message::BuildFinished(completed) if completed.success);
            if let Message::CompilerArtifact(artifact) = message {
                if artifact.package_id != *self.package_id
                    || artifact.manifest_path.as_std_path() != self.manifest_path
                    || artifact.target != *self.target
                    || artifact.profile.test
                    || artifact.executable.is_none()
                {
                    continue;
                }
                let mut features = artifact.features.clone();
                features.sort();
                if features != self.features {
                    continue;
                }
                if artifact.fresh {
                    return Err(PackageError::ArtifactFresh);
                }
                if selected.replace(artifact).is_some() {
                    return Err(PackageError::ArtifactAmbiguous);
                }
            }
        }
        if !finished {
            return Err(PackageError::BuildNotFinished);
        }
        selected.ok_or(PackageError::ArtifactMissing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn artifact() -> Value {
        json!({"reason":"compiler-artifact","package_id":"path+file:///workspace/precision#0.0.0",
            "manifest_path":"/workspace/precision/Cargo.toml",
            "target":{"kind":["bin"],"crate_types":["bin"],"name":"precision",
                "src_path":"/workspace/precision/src/main.rs","edition":"2024",
                "doc":true,"doctest":false,"test":true},
            "profile":{"opt_level":"3","debuginfo":0,"debug_assertions":false,
                "overflow_checks":false,"test":false},"features":["default","mcp"],
            "filenames":["/private/target/precision"],"executable":"/private/target/precision","fresh":false})
    }

    fn selection(artifact: &Artifact) -> ArtifactSelection<'_> {
        ArtifactSelection::builder()
            .package_id(&artifact.package_id)
            .manifest_path(artifact.manifest_path.as_std_path())
            .target(&artifact.target)
            .features(&artifact.features)
            .build()
    }

    fn messages(artifacts: &[Value], final_message: &Value) -> Vec<u8> {
        artifacts
            .iter()
            .chain(std::iter::once(final_message))
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n")
            .into_bytes()
    }

    #[test]
    fn only_the_exact_current_non_test_artifact_is_selected() {
        let expected: Artifact = serde_json::from_value(artifact()).unwrap();
        let selected = selection(&expected)
            .select(&messages(
                &[artifact()],
                &json!({"reason":"build-finished","success":true}),
            ))
            .unwrap();
        assert_eq!(selected, expected);
        for (path, replacement) in [
            ("/package_id", json!("another-package")),
            ("/manifest_path", json!("/stale/Cargo.toml")),
            ("/target/name", json!("another-bin")),
            ("/target/src_path", json!("/stale/main.rs")),
            ("/target/kind", json!(["example"])),
            ("/profile/test", json!(true)),
            ("/features", json!(["other-feature"])),
            ("/executable", Value::Null),
        ] {
            let mut wrong = artifact();
            *wrong.pointer_mut(path).unwrap() = replacement;
            assert!(
                matches!(
                    selection(&expected).select(&messages(
                        &[wrong],
                        &json!({"reason":"build-finished","success":true})
                    )),
                    Err(PackageError::ArtifactMissing)
                ),
                "{path}"
            );
        }
    }

    #[test]
    fn stale_ambiguous_malformed_and_incomplete_builds_are_refused() {
        let expected: Artifact = serde_json::from_value(artifact()).unwrap();
        let mut stale = artifact();
        stale["fresh"] = json!(true);
        assert!(matches!(
            selection(&expected).select(&messages(
                &[stale],
                &json!({"reason":"build-finished","success":true})
            )),
            Err(PackageError::ArtifactFresh)
        ));
        assert!(matches!(
            selection(&expected).select(&messages(
                &[artifact(), artifact()],
                &json!({"reason":"build-finished","success":true})
            )),
            Err(PackageError::ArtifactAmbiguous)
        ));
        for final_message in [
            json!({"reason":"build-finished","success":false}),
            artifact(),
        ] {
            assert!(matches!(
                selection(&expected).select(&messages(&[], &final_message)),
                Err(PackageError::BuildNotFinished)
            ));
        }
        assert!(matches!(
            selection(&expected).select(b"{broken"),
            Err(PackageError::CompilerMessage(_))
        ));
    }
}
