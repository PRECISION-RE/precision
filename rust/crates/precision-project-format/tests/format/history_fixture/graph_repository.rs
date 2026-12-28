use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use precision_version_control::{CommitMetadata, RevisionId, VersionControl};
use precision_version_control_gix::{GixVersionControl, RepositorySetup};

pub(crate) struct GraphRepository {
    directory: tempfile::TempDir,
    pub(crate) connector: GixVersionControl,
}

impl GraphRepository {
    pub(crate) fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let connector = GixVersionControl::initialize(
            directory.path(),
            &RepositorySetup::new("precision merge-driver", ".state"),
        )
        .unwrap();
        std::fs::write(directory.path().join("empty-global.config"), b"").unwrap();
        Self {
            directory,
            connector,
        }
    }

    pub(crate) fn root(&self) -> &Path {
        self.directory.path()
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new("git");
        command
            .current_dir(self.root())
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(arguments)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.root().join("empty-global.config"))
            .env("GIT_INDEX_FILE", self.root().join("fixture-index"))
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", "true")
            .env("GIT_AUTHOR_NAME", "Historical Author")
            .env("GIT_AUTHOR_EMAIL", "history.author@example.test")
            .env("GIT_COMMITTER_NAME", "Historical Committer")
            .env("GIT_COMMITTER_EMAIL", "history.committer@example.test");
        command
    }

    pub(crate) fn git(&self, arguments: &[&str]) -> String {
        let output = self.command(arguments).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn git_input(&self, arguments: &[&str], bytes: &[u8]) -> String {
        let mut child = self
            .command(arguments)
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
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    pub(crate) fn blob(&self, bytes: &[u8]) -> String {
        self.git_input(&["hash-object", "-w", "--stdin"], bytes)
    }

    pub(crate) fn tree(&self, entries: &str) -> RevisionId {
        RevisionId::new(self.git_input(&["mktree"], entries.as_bytes())).unwrap()
    }

    pub(crate) fn commit(
        &self,
        parents: &[RevisionId],
        files: &[(&str, &[u8])],
        seconds: i64,
    ) -> RevisionId {
        self.git(&["read-tree", "--empty"]);
        for (path, bytes) in files {
            let blob = self.blob(bytes);
            self.git(&[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("100644,{blob},{path}"),
            ]);
        }
        let tree = RevisionId::new(self.git(&["write-tree"])).unwrap();
        self.commit_tree(parents, &tree, seconds)
    }

    pub(crate) fn commit_tree(
        &self,
        parents: &[RevisionId],
        tree: &RevisionId,
        seconds: i64,
    ) -> RevisionId {
        let mut command = self.command(&["commit-tree", tree.as_str(), "-m", "historical fixture"]);
        command
            .env("GIT_AUTHOR_DATE", format!("{seconds} +0000"))
            .env("GIT_COMMITTER_DATE", format!("{seconds} +0000"));
        for parent in parents {
            command.args(["-p", parent.as_str()]);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        RevisionId::new(String::from_utf8(output.stdout).unwrap().trim()).unwrap()
    }

    pub(crate) fn metadata(&self, revision: &RevisionId) -> CommitMetadata {
        self.connector.commit_metadata(revision).unwrap()
    }

    pub(crate) fn remove_object(&self, object: &RevisionId) {
        let (directory, file) = object.as_str().split_at(2);
        let path = self.root().join(".git/objects").join(directory).join(file);
        #[cfg(windows)]
        {
            let mut permissions = std::fs::metadata(&path).unwrap().permissions();
            #[expect(
                clippy::permissions_set_readonly_false,
                reason = "Windows readonly attribute on a deliberately removed fixture object."
            )]
            permissions.set_readonly(false);
            std::fs::set_permissions(&path, permissions).unwrap();
        }
        std::fs::remove_file(path).unwrap();
    }
}
