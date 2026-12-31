use std::collections::BTreeMap;
use std::path::Path;

use gix::ObjectId;
use gix::objs::Kind;
use precision_no_follow::Reader;
use precision_version_control::VersionControlError;

use super::project_files::ProjectFile;
use super::write::read_managed;
use crate::constants::{ATTRIBUTES_FILE, IGNORE_FILE, PROJECT_DIRECTORY};

/// The managed files of a tree with their blobs: the project tree and the two files that carry the setup.
pub(crate) fn managed_files(
    repo: &gix::Repository,
    tree: Option<ObjectId>,
) -> Result<BTreeMap<String, ObjectId>, VersionControlError> {
    let mut found = BTreeMap::new();
    let Some(tree) = tree else {
        return Ok(found);
    };
    let tree = repo
        .find_tree(tree)
        .map_err(|error| VersionControlError::git("read the tree", error))?;
    let decoded = tree
        .decode()
        .map_err(|error| VersionControlError::git("decode the tree", error))?;
    for entry in &decoded.entries {
        let name = entry.filename.to_string();
        if name == PROJECT_DIRECTORY && entry.mode.is_tree() {
            flatten(repo, entry.oid.to_owned(), &name, &mut found)?;
        } else if (name == ATTRIBUTES_FILE || name == IGNORE_FILE) && !entry.mode.is_tree() {
            found.insert(name, entry.oid.to_owned());
        }
    }
    Ok(found)
}

fn flatten(
    repo: &gix::Repository,
    tree: ObjectId,
    prefix: &str,
    found: &mut BTreeMap<String, ObjectId>,
) -> Result<(), VersionControlError> {
    let tree = repo
        .find_tree(tree)
        .map_err(|error| VersionControlError::git("read a tree", error))?;
    let decoded = tree
        .decode()
        .map_err(|error| VersionControlError::git("decode a tree", error))?;
    for entry in &decoded.entries {
        let path = format!("{prefix}/{}", entry.filename);
        if entry.mode.is_tree() {
            flatten(repo, entry.oid.to_owned(), &path, found)?;
        } else {
            found.insert(path, entry.oid.to_owned());
        }
    }
    Ok(())
}

/// The blob id each of `files` has, read from the disk.
pub(crate) fn working_blobs(
    repo: &gix::Repository,
    root: &Path,
    files: &[ProjectFile],
) -> Result<BTreeMap<String, ObjectId>, VersionControlError> {
    let mut blobs = BTreeMap::new();
    let mut reader = Reader::new(root);
    for file in files {
        let bytes = read_managed(&mut reader, file)?;
        let id = gix::objs::compute_hash(repo.object_hash(), Kind::Blob, &bytes)
            .map_err(|error| VersionControlError::git("hash a file", error))?;
        blobs.insert(file.relative.clone(), id);
    }
    Ok(blobs)
}

/// The paths that are in one of the maps and not in the other, or have another blob in each; sorted.
pub(crate) fn differing_paths(
    tree: &BTreeMap<String, ObjectId>,
    working: &BTreeMap<String, ObjectId>,
) -> Vec<String> {
    let mut paths: Vec<String> = tree
        .iter()
        .filter(|(path, id)| working.get(*path) != Some(id))
        .map(|(path, _)| path.clone())
        .chain(
            working
                .keys()
                .filter(|path| !tree.contains_key(*path))
                .cloned(),
        )
        .collect();
    paths.sort_unstable();
    paths.dedup();
    paths
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use gix::ObjectId;

    use super::differing_paths;

    fn id(byte: u8) -> ObjectId {
        ObjectId::from_bytes_or_panic(&[byte; 20])
    }

    #[test]
    fn added_deleted_and_modified_paths_differ_and_equal_ones_do_not() {
        let tree = BTreeMap::from([
            ("same".to_owned(), id(1)),
            ("modified".to_owned(), id(2)),
            ("deleted".to_owned(), id(3)),
        ]);
        let working = BTreeMap::from([
            ("same".to_owned(), id(1)),
            ("modified".to_owned(), id(9)),
            ("added".to_owned(), id(4)),
        ]);
        assert_eq!(
            differing_paths(&tree, &working),
            ["added", "deleted", "modified"]
        );
    }
}
