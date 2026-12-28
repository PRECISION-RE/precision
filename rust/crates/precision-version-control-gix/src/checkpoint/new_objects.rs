use std::collections::BTreeMap;

use gix::ObjectId;
use precision_version_control::VersionControlError;

/// Lists the trees and blobs that `new_tree` holds and `base_tree` does not: what a checkpoint had to write.
///
/// A subtree or a blob with the same name and the same object as in the base is the same object, written by an
/// earlier checkpoint, and is not listed or entered. The listing includes `new_tree` itself when it differs from
/// the base.
pub(crate) fn collect(
    repo: &gix::Repository,
    new_tree: ObjectId,
    base_tree: Option<ObjectId>,
) -> Result<Vec<ObjectId>, VersionControlError> {
    let mut found = Vec::new();
    if Some(new_tree) != base_tree {
        collect_into(repo, new_tree, base_tree, &mut found)?;
    }
    Ok(found)
}

fn collect_into(
    repo: &gix::Repository,
    new_tree: ObjectId,
    base_tree: Option<ObjectId>,
    found: &mut Vec<ObjectId>,
) -> Result<(), VersionControlError> {
    found.push(new_tree);
    let base_entries = match base_tree {
        Some(base) => entries_of(repo, base)?,
        None => BTreeMap::new(),
    };
    for (name, (id, is_tree)) in entries_of(repo, new_tree)? {
        let base_entry = base_entries.get(&name);
        if base_entry.is_some_and(|(base_id, _)| *base_id == id) {
            continue;
        }
        if is_tree {
            let base_subtree = base_entry
                .filter(|(_, base_is_tree)| *base_is_tree)
                .map(|(base_id, _)| *base_id);
            collect_into(repo, id, base_subtree, found)?;
        } else {
            found.push(id);
        }
    }
    Ok(())
}

/// The entries of a tree: name, object and whether it is a subtree.
fn entries_of(
    repo: &gix::Repository,
    tree: ObjectId,
) -> Result<BTreeMap<Vec<u8>, (ObjectId, bool)>, VersionControlError> {
    let tree = repo
        .find_tree(tree)
        .map_err(|error| VersionControlError::git("read a tree", error))?;
    let decoded = tree
        .decode()
        .map_err(|error| VersionControlError::git("decode a tree", error))?;
    Ok(decoded
        .entries
        .iter()
        .map(|entry| {
            (
                entry.filename.to_vec(),
                (entry.oid.to_owned(), entry.mode.is_tree()),
            )
        })
        .collect())
}
