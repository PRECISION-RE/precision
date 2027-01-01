//! Walks what a repository tracks, one folder level at a time, along the way to the folder that is asked about.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Component, Path};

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

/// How far a walk has come: the bytes the repository records.
#[derive(Clone)]
struct Spelled {
    recorded: Vec<u8>,
    folder: bool,
}

impl Spelled {
    /// Where every walk starts: at the working tree, which is a folder.
    const fn start() -> Self {
        Self {
            recorded: Vec::new(),
            folder: true,
        }
    }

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

    /// The entries of `paths`, those of an index, that the file system reads as the folder.
    pub(super) fn in_index(&self, paths: Vec<&BStr>) -> Vec<Reached> {
        let mut frontier = vec![(Spelled::start(), paths)];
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
        let mut frontier = vec![(Spelled::start(), Some(root))];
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
        // Joined to a folder, anything else leads where its author chose, a share included.
        if !is_one_name(&written) {
            return None;
        }
        let mut recorded = spelled.recorded.clone();
        if !recorded.is_empty() {
            recorded.push(PATH_SEPARATOR);
        }
        recorded.extend_from_slice(name);
        let below = Spelled { recorded, folder };
        // The same spelling needs no look at the disk.
        let expected = *self.names.get(depth)?;
        if written == expected {
            return Some(below);
        }
        // Both are asked below the folders of the way, which are real ones, never below a spelling of the author.
        // The entries are compared, no link followed: a link that stands where a recorded folder would is not that
        // folder. What the file system cannot be asked about counts as the folder.
        let mut parent = self.working_tree.to_path_buf();
        parent.extend(self.names.iter().take(depth));
        precision_no_follow::same_entry(&parent.join(&written), &parent.join(expected))
            .unwrap_or(true)
            .then_some(below)
    }
}

/// Whether this system reads `name` as the name of one entry of a folder, not as a path, a drive, a share or a device.
fn is_one_name(name: &OsStr) -> bool {
    let mut components = Path::new(name).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(only)), None) if only == name
    )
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
    use std::ffi::OsStr;

    use gix::bstr::ByteSlice;

    use super::{could_name, disk_name, is_one_name};

    #[test]
    fn what_a_system_reads_as_more_than_one_name_is_the_name_of_no_entry() {
        for name in ["", ".", "..", "a/b", "a/", "/a", "../.precision"] {
            assert!(!is_one_name(OsStr::new(name)), "{name:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_a_separator_a_drive_a_share_or_a_device_makes_no_name() {
        for name in [
            r"a\b",
            r"a\",
            r"\a",
            r"a\.",
            "C:",
            "C:a",
            r"C:\Users",
            r"\\localhost\pipe\a~1",
            r"\\?\C:\a",
            r"\\.\pipe\a",
        ] {
            assert!(!is_one_name(OsStr::new(name)), "{name:?}");
        }
    }

    #[test]
    fn a_spelling_of_the_folder_is_one_name() {
        for name in [
            ".precision",
            "PRECIS~1",
            ".precision.",
            ".precision .",
            ".precision::$INDEX_ALLOCATION",
            ".preci\u{200c}sion",
        ] {
            assert!(is_one_name(OsStr::new(name)), "{name:?}");
        }
        // Bytes that are no text are one name too.
        for bytes in [&b"caf\xe9"[..], b"x\x85y", b".precision\xff"] {
            assert!(is_one_name(&disk_name(bytes.as_bstr())), "{bytes:?}");
        }
    }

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
