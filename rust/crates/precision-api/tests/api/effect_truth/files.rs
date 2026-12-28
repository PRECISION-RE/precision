use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use precision_project::constants::{LOCAL_STATE_DIRECTORY, STORE_FILE_NAME};

pub(super) fn store_path(root: &Path) -> PathBuf {
    root.join(LOCAL_STATE_DIRECTORY).join(STORE_FILE_NAME)
}

type Snapshot = BTreeMap<PathBuf, Option<(SystemTime, u64, Vec<u8>)>>;

/// Every directory and the bytes and modification time of every file.
/// A pass can create and clear its in-flight record, which touches its parent directory.
/// The store can be locked on Windows. Watch its transactions, size and time instead.
pub(super) fn files(root: &Path) -> Snapshot {
    let store = store_path(root);
    let mut found = Snapshot::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let metadata = std::fs::symlink_metadata(&path).unwrap();
            let state = if metadata.is_dir() {
                folders.push(path.clone());
                None
            } else {
                assert!(
                    metadata.is_file(),
                    "unexpected project entry {}",
                    path.display()
                );
                let bytes = if path == store {
                    Vec::new()
                } else {
                    std::fs::read(&path).unwrap()
                };
                Some((metadata.modified().unwrap(), metadata.len(), bytes))
            };
            found.insert(path, state);
        }
    }
    found
}

pub(super) fn changed(before: &Snapshot, after: &Snapshot) -> BTreeSet<PathBuf> {
    before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .cloned()
        .collect()
}
