use precision_version_control::RevisionId;

use super::super::common::{commit_tree, raw_object};
use crate::common::TestRepository;

pub(super) fn tree(
    repository: &TestRepository,
    entries: &[(u32, &[u8], &RevisionId)],
) -> RevisionId {
    let mut bytes = Vec::new();
    for (mode, name, object) in entries {
        bytes.extend_from_slice(format!("{mode:o} ").as_bytes());
        bytes.extend_from_slice(name);
        bytes.push(0);
        bytes.extend_from_slice(
            gix::ObjectId::from_hex(object.as_str().as_bytes())
                .unwrap()
                .as_slice(),
        );
    }
    raw_object(repository, "tree", &bytes)
}

pub(super) fn project_commit(repository: &TestRepository, project: &RevisionId) -> RevisionId {
    let root = tree(repository, &[(0o40000, b"precision", project)]);
    commit_tree(repository, root.as_str(), &[], "historical project")
}
