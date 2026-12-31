//! Walks what a repository tracks, one folder level at a time, along the way to the folder that is asked about.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use gix::ObjectId;
use gix::bstr::{BStr, BString, ByteSlice};

use super::disk_name::disk_name;
use crate::constants::PATH_SEPARATOR;

/// What a tree holds under one name.
#[derive(Debug)]
pub(super) struct Entry {
    pub(super) name: BString,
    pub(super) folder: bool,
    pub(super) id: ObjectId,
}

/// The way from a working tree to the folder that is asked about.
#[derive(Debug)]
pub(super) struct Way<'path> {
    working_tree: &'path Path,
    names: Vec<&'path OsStr>,
}

/// An entry reached along the way.
#[derive(Debug)]
pub(super) struct Reached {
    /// As the repository records it, a byte that is no text replaced.
    pub(super) path: String,
    /// Whether something is tracked below it.
    pub(super) folder: bool,
}

/// How far a walk has come: the bytes the repository records, and where git writes them.
#[derive(Clone)]
struct Spelled {
    recorded: Vec<u8>,
    written: PathBuf,
    folder: bool,
}

impl Spelled {
    fn reached(self) -> Reached {
        Reached {
            path: String::from_utf8_lossy(&self.recorded).into_owned(),
            folder: self.folder,
        }
    }
}

/// What an index holds under one name of a level.
#[derive(Default)]
struct Held<'index> {
    /// The paths below the name, from the next level on.
    below: Vec<&'index BStr>,
    /// Whether something is tracked below the name.
    folder: bool,
}

impl<'path> Way<'path> {
    /// The way to `relative` below `working_tree`.
    pub(super) fn new(working_tree: &'path Path, relative: &'path Path) -> Self {
        Self {
            working_tree,
            names: relative.iter().collect(),
        }
    }

    fn start(&self) -> Spelled {
        Spelled {
            recorded: Vec::new(),
            written: self.working_tree.to_path_buf(),
            folder: true,
        }
    }

    /// The entries of `paths`, those of an index, that the file system reads as the folder.
    pub(super) fn in_index(&self, paths: Vec<&BStr>) -> Vec<Reached> {
        let mut frontier = vec![(self.start(), paths)];
        for depth in 0..self.names.len() {
            let mut next = Vec::new();
            for (spelled, paths) in frontier {
                let mut held: BTreeMap<&[u8], Held<'_>> = BTreeMap::new();
                for path in paths {
                    let (name, below) = match path.split_once_str(&[PATH_SEPARATOR]) {
                        Some((name, below)) => (name, Some(below)),
                        None => (path.as_bytes(), None),
                    };
                    if !self.could_be(name.as_bstr(), depth) {
                        continue;
                    }
                    let entry = held.entry(name).or_default();
                    if let Some(below) = below {
                        entry.folder = true;
                        // A folder that a sparse index lists as one entry has nothing below it here.
                        if !below.is_empty() {
                            entry.below.push(below.as_bstr());
                        }
                    }
                }
                for (name, entry) in held {
                    if let Some(spelled) =
                        self.spelling(&spelled, name.as_bstr(), entry.folder, depth)
                    {
                        next.push((spelled, entry.below));
                    }
                }
            }
            frontier = next;
        }
        frontier
            .into_iter()
            .map(|(spelled, _)| spelled.reached())
            .collect()
    }

    /// The entries of the tree `root`, that of a commit, that the file system reads as the folder.
    /// `entries` gives what a tree holds.
    pub(super) fn in_tree<E>(
        &self,
        root: ObjectId,
        mut entries: impl FnMut(ObjectId) -> Result<Vec<Entry>, E>,
    ) -> Result<Vec<Reached>, E> {
        let mut frontier = vec![(self.start(), Some(root))];
        for depth in 0..self.names.len() {
            let mut next = Vec::new();
            for (spelled, tree) in frontier {
                let Some(tree) = tree else {
                    continue;
                };
                for entry in entries(tree)? {
                    if let Some(spelled) =
                        self.spelling(&spelled, entry.name.as_bstr(), entry.folder, depth)
                    {
                        next.push((spelled, entry.folder.then_some(entry.id)));
                    }
                }
            }
            frontier = next;
        }
        Ok(frontier
            .into_iter()
            .map(|(spelled, _)| spelled.reached())
            .collect())
    }

    /// Whether the file system could read `name` as the way at `depth`, which only the file system then says.
    fn could_be(&self, name: &BStr, depth: usize) -> bool {
        self.names
            .get(depth)
            .is_some_and(|expected| could_name(name.to_str().ok(), expected.to_str()))
    }

    /// Where the entry `name` below `spelled` leads, when the file system reads it as the way at `depth`.
    fn spelling(
        &self,
        spelled: &Spelled,
        name: &BStr,
        folder: bool,
        depth: usize,
    ) -> Option<Spelled> {
        let last = depth + 1 == self.names.len();
        // Only a folder leads further.
        if (!folder && !last) || !self.could_be(name, depth) {
            return None;
        }
        let written = disk_name(name);
        let mut recorded = spelled.recorded.clone();
        if !recorded.is_empty() {
            recorded.push(PATH_SEPARATOR);
        }
        recorded.extend_from_slice(name);
        let below = Spelled {
            recorded,
            written: spelled.written.join(&written),
            folder,
        };
        // The same spelling needs no look at the disk.
        if written == *self.names.get(depth)? {
            return Some(below);
        }
        let mut expected = self.working_tree.to_path_buf();
        expected.extend(self.names.iter().take(depth + 1));
        // What the file system cannot be asked about counts as the folder.
        let entry =
            last && precision_no_follow::same_entry(&below.written, &expected).unwrap_or(true);
        let leads =
            folder && precision_no_follow::same_folder(&below.written, &expected).unwrap_or(true);
        (entry || leads).then_some(below)
    }
}

/// Whether some file system could read `name` as `expected`, `None` standing for a name that is not text.
/// What cannot be compared here matches: a name outside ASCII folds and composes as each system decides.
/// Of two names of ASCII, another case, dots or spaces after it, the name of a stream or a short name of the system
/// can be the same folder.
fn could_name(name: Option<&str>, expected: Option<&str>) -> bool {
    fn folded(name: &str) -> String {
        name.split(':')
            .next()
            .unwrap_or_default()
            .trim_end_matches(['.', ' '])
            .to_ascii_lowercase()
    }
    match (name, expected) {
        (Some(name), Some(expected)) if name.is_ascii() && expected.is_ascii() => {
            name.contains('~') || folded(name) == folded(expected)
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::could_name;

    #[test]
    fn every_spelling_a_system_could_read_as_the_folder_is_asked_to_it() {
        for name in [
            ".precision",
            ".PRECISION",
            ".Precision.",
            ".precision .",
            ".precision::$INDEX_ALLOCATION",
            "PRECIS~1",
            ".preci\u{200c}sion",
        ] {
            assert!(could_name(Some(name), Some(".precision")), "{name:?}");
        }
    }

    #[test]
    fn what_cannot_be_compared_is_asked_too() {
        // A folder whose name is outside ASCII can be the folder of a name of ASCII, and the other way.
        assert!(could_name(Some("works"), Some("wor\u{212a}s")));
        assert!(could_name(Some("wor\u{212a}s"), Some("works")));
        assert!(could_name(None, Some("caf\u{e9}")));
        assert!(could_name(Some("cafe"), None));
    }

    #[test]
    fn an_ordinary_name_is_not() {
        for name in [
            "src",
            "precision",
            ".precision-notes",
            ".preci",
            "Cargo.toml",
        ] {
            assert!(!could_name(Some(name), Some(".precision")), "{name}");
        }
    }
}
