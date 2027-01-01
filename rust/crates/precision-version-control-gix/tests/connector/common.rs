//! Builders shared by the integration tests of the git connector.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
    TrackingLevel,
};
use precision_version_control::{
    CheckpointFile, CheckpointRequest, CommitIdentity, JournalSpan, VersionControl,
    WrittenCheckpoint,
};
use precision_version_control_gix::{GixVersionControl, RepositorySetup};

use crate::constants::LOCAL_STATE_DIRECTORY;

/// A repository in a temporary directory, configured the way a test repository must be.
pub(crate) struct TestRepository {
    pub(crate) directory: tempfile::TempDir,
    pub(crate) connector: GixVersionControl,
}

impl TestRepository {
    /// A new repository, initialized by the connector, with a local identity and signing turned off.
    ///
    /// The workstation signs every commit through its global configuration, so every test repository turns
    /// signing off in its own configuration.
    pub(crate) fn new() -> Self {
        assert_isolated();
        let directory = tempfile::tempdir().unwrap();
        drop(
            GixVersionControl::initialize(
                directory.path(),
                &RepositorySetup::new("precision merge-driver", LOCAL_STATE_DIRECTORY),
            )
            .unwrap(),
        );
        let mut config = fs::OpenOptions::new()
            .append(true)
            .open(directory.path().join(".git").join("config"))
            .unwrap();
        writeln!(
            config,
            "[user]\n\tname = Test Person\n\temail = test@example.test\n[commit]\n\tgpgsign = false"
        )
        .unwrap();
        drop(config);
        let connector = GixVersionControl::open(directory.path()).unwrap();
        Self {
            directory,
            connector,
        }
    }

    pub(crate) fn root(&self) -> &Path {
        self.directory.path()
    }

    /// Writes a file of the project tree.
    pub(crate) fn write(&self, relative: &str, content: &str) {
        let path = self.root().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    pub(crate) fn remove(&self, relative: &str) {
        fs::remove_file(self.root().join(relative)).unwrap();
    }

    /// The regular files of the project tree on the disk, as a checkpoint request carries them.
    pub(crate) fn disk_files(&self) -> Vec<CheckpointFile> {
        let mut files = Vec::new();
        collect_files(&self.root().join("precision"), "precision", &mut files);
        files.sort_by(|left, right| left.path().cmp(right.path()));
        files
    }

    /// A checkpoint of the project tree as the disk holds it, at the complete level, covering entries 1 to 3.
    pub(crate) fn request(&self) -> CheckpointRequest {
        self.request_at(TrackingLevel::Complete, 1, 3)
    }

    /// A checkpoint of the project tree as the disk holds it, covering the entries `first` to `last`.
    pub(crate) fn request_at(
        &self,
        level: TrackingLevel,
        first: u64,
        last: u64,
    ) -> CheckpointRequest {
        Self::request_of(level, first, last, self.disk_files())
    }

    /// A checkpoint of exactly `files`, at the complete level, covering entries 1 to 3.
    pub(crate) fn request_with(files: Vec<CheckpointFile>) -> CheckpointRequest {
        Self::request_of(TrackingLevel::Complete, 1, 3, files)
    }

    fn request_of(
        level: TrackingLevel,
        first: u64,
        last: u64,
        files: Vec<CheckpointFile>,
    ) -> CheckpointRequest {
        let record = AttributionRecord::builder()
            .client(ClientName::new("mcp").unwrap())
            .author(AuthorName::new("Ada Lovelace").unwrap())
            .llm(LlmParticipation::new(
                Some(ModelName::new("model-test").unwrap()),
                DecisionOrigin::Llm,
            ))
            .build();
        CheckpointRequest::builder()
            .attribution(level.project(&record))
            .span(JournalSpan::new(first, last))
            .format("0.0.0")
            .summary("checkpoint of the project tree")
            .identity(identity())
            .files(files)
            .build()
    }

    /// The stock git executable run in the repository, as the test oracle.
    pub(crate) fn git(&self, arguments: &[&str]) -> Output {
        git_in(self.root(), arguments)
    }

    /// The standard output of a git command that must succeed.
    pub(crate) fn git_output(&self, arguments: &[&str]) -> String {
        let output = self.git(arguments);
        assert!(
            output.status.success(),
            "git {arguments:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// Runs the whole checkpoint protocol and returns the written checkpoint.
    pub(crate) fn checkpoint(&self, request: &CheckpointRequest) -> WrittenCheckpoint {
        let written = self.connector.write_checkpoint(request).unwrap();
        self.connector.validate_checkpoint(&written).unwrap();
        self.connector.advance(&written).unwrap();
        written
    }

    /// Asserts that git itself finds the repository sound and the working tree clean.
    pub(crate) fn assert_sound_and_clean(&self) {
        let fsck = self.git(&["fsck", "--full", "--strict"]);
        assert!(
            fsck.status.success(),
            "git fsck failed: {}{}",
            String::from_utf8_lossy(&fsck.stdout),
            String::from_utf8_lossy(&fsck.stderr)
        );
        assert_eq!(self.git_output(&["status", "--porcelain"]), "");
    }
}

/// Fails a test that did not start with `isolate!()` before it reaches a repository.
fn assert_isolated() {
    assert!(
        crate::isolation::isolated(),
        "a test of the connector starts with isolate!()"
    );
}

pub(crate) fn git_in(directory: &Path, arguments: &[&str]) -> Output {
    assert_isolated();
    Command::new("git")
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("the git executable must be available as the test oracle")
}

pub(crate) fn identity() -> CommitIdentity {
    CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap()
}

/// Path of the loose object `id` in the repository at `root`.
pub(crate) fn loose_object(root: &Path, id: &str) -> PathBuf {
    let (fan_out, rest) = id.split_at(2);
    root.join(".git").join("objects").join(fan_out).join(rest)
}

/// Owner-write permission for deliberate object corruption in tests.
#[cfg(unix)]
pub(crate) fn make_writable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o600);
    fs::set_permissions(path, permissions).unwrap();
}

/// Writable file attribute for deliberate object corruption in tests.
#[cfg(windows)]
#[expect(
    clippy::permissions_set_readonly_false,
    reason = "Windows readonly attribute; Unix uses owner-write permissions."
)]
pub(crate) fn make_writable(path: &Path) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions).unwrap();
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn make_writable(_path: &Path) {}

/// A first set of project files.
pub(crate) fn populate(repository: &TestRepository) {
    repository.write("precision/project.json", "{\"format\":\"0.0.0\"}\n");
    repository.write(
        "precision/entities/runtime_image/000000000040/1000.jsonl",
        "{\"record\":1}\n",
    );
    repository.write(
        "precision/entities/runtime_image/000000000040/2000.jsonl",
        "{\"record\":2}\n",
    );
}

fn collect_files(directory: &Path, relative: &str, files: &mut Vec<CheckpointFile>) {
    let Ok(listing) = fs::read_dir(directory) else {
        return;
    };
    for entry in listing {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        let child = format!("{relative}/{name}");
        if entry.file_type().unwrap().is_dir() {
            collect_files(&entry.path(), &child, files);
        } else {
            files.push(CheckpointFile::new(child, fs::read(entry.path()).unwrap()));
        }
    }
}
