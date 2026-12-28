use std::io::Write;
use std::process::{Command, Stdio};

use precision_version_control::RevisionId;

use crate::common::{TestRepository, populate};

pub(super) fn repository() -> (TestRepository, RevisionId) {
    let repository = TestRepository::new();
    populate(&repository);
    repository.checkpoint(&repository.request());
    let base = commit(&repository, &[], "base");
    (repository, base)
}

pub(super) fn commit(
    repository: &TestRepository,
    parents: &[RevisionId],
    message: &str,
) -> RevisionId {
    let tree = repository.git_output(&["rev-parse", "HEAD^{tree}"]);
    commit_tree(repository, tree.trim(), parents, message)
}

pub(super) fn commit_tree(
    repository: &TestRepository,
    tree: &str,
    parents: &[RevisionId],
    message: &str,
) -> RevisionId {
    let seconds = parents
        .iter()
        .map(|parent| {
            repository
                .git_output(&["show", "-s", "--format=%ct", parent.as_str()])
                .trim()
                .parse::<u64>()
                .unwrap()
        })
        .max()
        .map_or(1_700_000_000, |seconds| seconds + 1);
    let mut command = Command::new("git");
    command
        .current_dir(repository.root())
        .args(["commit-tree", tree])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", "Graph Author")
        .env("GIT_AUTHOR_EMAIL", "graph.author@example.test")
        .env("GIT_COMMITTER_NAME", "Graph Committer")
        .env("GIT_COMMITTER_EMAIL", "graph.committer@example.test")
        .env("GIT_AUTHOR_DATE", format!("{seconds} +0530"))
        .env("GIT_COMMITTER_DATE", format!("{} -0700", seconds + 1));
    for parent in parents {
        command.args(["-p", parent.as_str()]);
    }
    let output = command.args(["-m", message]).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    RevisionId::new(String::from_utf8(output.stdout).unwrap().trim()).unwrap()
}

pub(super) fn raw_object(repository: &TestRepository, kind: &str, bytes: &[u8]) -> RevisionId {
    let mut child = Command::new("git")
        .current_dir(repository.root())
        .args(["hash-object", "-w", "--stdin", "-t", kind, "--literally"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    RevisionId::new(String::from_utf8(output.stdout).unwrap().trim()).unwrap()
}
