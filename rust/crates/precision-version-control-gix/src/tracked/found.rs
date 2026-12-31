use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use precision_version_control::TrackedPath;

use super::levels::Reached;

/// Where a repository holds a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Index,
    Tip,
}

/// The paths found, each once with the places that hold it.
#[derive(Debug, Default)]
pub(super) struct Found(BTreeMap<(PathBuf, String), Vec<(Place, bool)>>);

impl Found {
    pub(super) fn insert(&mut self, repository: &Path, reached: Reached, place: Place) {
        self.0
            .entry((repository.to_path_buf(), reached.path))
            .or_default()
            .push((place, reached.folder));
    }

    pub(super) fn into_paths(self) -> Vec<TrackedPath> {
        self.0
            .into_iter()
            .map(|((repository, path), held)| TrackedPath {
                repository,
                path,
                folder: held.iter().any(|(_, folder)| *folder),
                in_index: held.iter().any(|(place, _)| *place == Place::Index),
                in_tip: held.iter().any(|(place, _)| *place == Place::Tip),
            })
            .collect()
    }
}
