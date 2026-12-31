use std::path::PathBuf;

/// A path that a repository tracks at a folder or below it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct TrackedPath {
    /// The working tree of the repository that tracks it.
    pub repository: PathBuf,
    /// The entry of that repository that the file system reads as the folder, joined by `/`, as it is spelled there.
    /// A byte that is no text is replaced, and such a path names nothing a command line could.
    pub path: String,
    /// Whether the entry is a folder, something being tracked below it.
    pub folder: bool,
    /// Whether the index of the repository lists it.
    pub in_index: bool,
    /// Whether the commit of the current branch holds it.
    pub in_tip: bool,
}
