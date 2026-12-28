use super::ConflictPathError;
use crate::constants::{CONFLICTS_DIRECTORY, PROJECT_DIRECTORY};
use crate::layout::{parse_record_path, record_path};
use precision_claims::ConflictId;

/// Canonical file of one conflict's immutable reviews, relative to the project root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConflictPath(ConflictId);
const DIRECTORY: &[&str] = &[PROJECT_DIRECTORY, CONFLICTS_DIRECTORY];
impl ConflictPath {
    /// Review-file identity without a binary address or synthetic subject.
    #[must_use]
    pub const fn for_conflict(conflict: ConflictId) -> Self {
        Self(conflict)
    }
    /// Conflict whose review records the file retains.
    #[must_use]
    pub const fn conflict(&self) -> ConflictId {
        self.0
    }
    /// Project-relative JSONL path with canonical conflict digest spelling.
    #[must_use]
    pub fn relative_path(&self) -> String {
        record_path(DIRECTORY, self.0)
    }
    /// Admits only canonical project-relative conflict paths.
    ///
    /// # Errors
    /// [`ConflictPathError`] naming the invalid path, extension or identifier.
    pub fn parse(relative: &str) -> Result<Self, ConflictPathError> {
        let (file, text) = parse_record_path(
            relative,
            DIRECTORY,
            |path| ConflictPathError::NotAConflictPath {
                path: path.to_owned(),
            },
            |component| ConflictPathError::FileExtension {
                component: component.to_owned(),
            },
        )?;
        let conflict = text
            .parse()
            .map_err(|source| ConflictPathError::Identifier {
                component: file.to_owned(),
                source,
            })?;
        Ok(Self(conflict))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_keep_the_full_conflict_digest_and_refuse_other_grammars() {
        let id: ConflictId = "ab".repeat(32).parse().unwrap();
        let path = ConflictPath::for_conflict(id);
        assert_eq!(
            path.relative_path(),
            format!("precision/conflicts/{id}.jsonl")
        );
        assert_eq!(ConflictPath::parse(&path.relative_path()).unwrap(), path);
        assert_eq!(path.conflict(), id);
        for relative in [
            format!("precision/types/{id}.jsonl"),
            format!("precision/conflicts/../{id}.jsonl"),
            format!("/precision/conflicts/{id}.jsonl"),
        ] {
            assert!(matches!(
                ConflictPath::parse(&relative),
                Err(ConflictPathError::NotAConflictPath { .. })
            ));
        }
        assert!(matches!(
            ConflictPath::parse(&format!("precision/conflicts/{id}.json")),
            Err(ConflictPathError::FileExtension { .. })
        ));
        assert!(matches!(
            ConflictPath::parse("precision/conflicts/AB.jsonl"),
            Err(ConflictPathError::Identifier { .. })
        ));
    }
}
