use super::entity_path::EntityPath;
use super::error::ProjectFileError;
use super::evidence_path::EvidencePath;
use crate::constants::{
    CONFLICTS_DIRECTORY, EVIDENCE_DIRECTORY, MANIFEST_FILE_NAME, PATH_SEPARATOR, PROJECT_DIRECTORY,
    RECORD_DOMAIN_PREFIX_COMPONENTS,
};
use crate::{ConflictPath, MergeReviewPath};

/// A file of the project tree, told apart by its project-relative path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProjectFile {
    /// The project manifest.
    Manifest,
    /// The entity file of one element.
    Entity(EntityPath),
    /// Immutable review records for one conflict.
    Conflict(ConflictPath),
    /// Immutable attributed reviews of one semantic merge record.
    MergeReview(MergeReviewPath),
    /// Content-addressed evidence file, named by the digest of its stored bytes.
    Evidence(EvidencePath),
}

impl ProjectFile {
    /// Project-relative path of the manifest, components joined by `/`.
    #[must_use]
    pub fn manifest_path() -> String {
        format!("{PROJECT_DIRECTORY}{PATH_SEPARATOR}{MANIFEST_FILE_NAME}")
    }

    /// Project-relative path of the file, components joined by `/`.
    #[must_use]
    pub fn relative_path(&self) -> String {
        match self {
            Self::Manifest => Self::manifest_path(),
            Self::Entity(path) => path.relative_path(),
            Self::Conflict(path) => path.relative_path(),
            Self::MergeReview(path) => path.relative_path(),
            Self::Evidence(path) => path.relative_path(),
        }
    }

    /// Tells which file of the tree `relative` names.
    ///
    /// # Errors
    ///
    /// [`ProjectFileError`] retaining the rejected entity or conflict path grammar.
    pub fn classify(relative: &str) -> Result<Self, ProjectFileError> {
        if relative == Self::manifest_path() {
            Ok(Self::Manifest)
        } else if MergeReviewPath::in_family(relative) {
            Ok(Self::MergeReview(MergeReviewPath::parse(relative)?))
        } else if relative
            .split(PATH_SEPARATOR)
            .take(RECORD_DOMAIN_PREFIX_COMPONENTS)
            .eq([PROJECT_DIRECTORY, CONFLICTS_DIRECTORY])
        {
            Ok(Self::Conflict(ConflictPath::parse(relative)?))
        } else if relative
            .split(PATH_SEPARATOR)
            .take(RECORD_DOMAIN_PREFIX_COMPONENTS)
            .eq([PROJECT_DIRECTORY, EVIDENCE_DIRECTORY])
        {
            Ok(Self::Evidence(EvidencePath::parse(relative)?))
        } else {
            Ok(Self::Entity(EntityPath::parse(relative)?))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ProjectFile, ProjectFileError};
    use crate::EntityPathError;

    #[test]
    fn the_manifest_path_is_classified_as_the_manifest() {
        assert_eq!(
            ProjectFile::classify(&ProjectFile::manifest_path()),
            Ok(ProjectFile::Manifest)
        );
    }

    #[test]
    fn a_file_spells_the_path_that_classifies_back_to_it() {
        let input = precision_binary_model::InputIdentity::of_content(b"image");
        let entity = ProjectFile::Entity(super::EntityPath::for_element(
            precision_claims::Element::new(
                input,
                precision_binary_model::StageAddress::RuntimeImage(
                    precision_binary_model::VirtualAddress::new(0x1000),
                ),
            ),
        ));
        let conflict = ProjectFile::Conflict(crate::ConflictPath::for_conflict(
            "ab".repeat(32).parse().unwrap(),
        ));
        for file in [ProjectFile::Manifest, entity, conflict] {
            assert_eq!(ProjectFile::classify(&file.relative_path()), Ok(file));
        }
    }

    #[test]
    fn an_entity_path_is_classified_as_an_entity() {
        let input = precision_binary_model::InputIdentity::of_content(b"image");
        let classified = ProjectFile::classify(&format!(
            "precision/entities/{input}/runtime_image/000000000040/1000.jsonl"
        ));
        assert!(matches!(classified, Ok(ProjectFile::Entity(_))));
    }

    #[test]
    fn an_evidence_path_is_classified_as_evidence_and_a_malformed_one_is_refused_as_such() {
        let address = precision_claims::EvidenceAddress::new(
            precision_binary_model::InputIdentity::of_content(b"evidence"),
        );
        let file = ProjectFile::Evidence(super::EvidencePath::for_address(address));
        assert_eq!(ProjectFile::classify(&file.relative_path()), Ok(file));
        let malformed = format!(
            "precision/evidence/{}/zz/{}.jsonl",
            &address.identity().to_string()[..2],
            address.identity()
        );
        assert!(matches!(
            ProjectFile::classify(&malformed),
            Err(ProjectFileError::Evidence(_))
        ));
    }

    #[test]
    fn any_other_path_is_refused() {
        assert!(matches!(
            ProjectFile::classify("precision/notes.txt"),
            Err(ProjectFileError::Entity(
                EntityPathError::NotAnEntityPath { .. }
            ))
        ));
    }
}

#[cfg(test)]
mod conflict_tests {
    use crate::{ConflictPathError, ProjectFile, ProjectFileError};
    #[test]
    fn malformed_review_paths_keep_the_conflict_parser_source() {
        for (path, expected_extension) in [
            ("precision/conflicts/invalid.json", true),
            ("precision/conflicts/invalid.jsonl", false),
        ] {
            let error = ProjectFile::classify(path).unwrap_err();
            assert!(
                matches!(&error, ProjectFileError::Conflict(source) if match source {
                    ConflictPathError::FileExtension { .. } => expected_extension,
                    ConflictPathError::Identifier { .. } => !expected_extension,
                    ConflictPathError::NotAConflictPath { .. } => false,
                })
            );
            assert!(std::error::Error::source(&error).is_some());
        }
    }
}
