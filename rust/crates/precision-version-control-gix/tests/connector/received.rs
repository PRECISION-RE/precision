//! What a repository received from someone else may hold: links where files belong, and files of a local state.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use precision_version_control::{TrackedPath, VersionControl, VersionControlError};
use precision_version_control_gix::{GixVersionControl, RepositorySetup};

use crate::common::{TestRepository, git_in};
use crate::constants::LOCAL_STATE_DIRECTORY;

fn git(root: &Path, arguments: &[&str]) -> String {
    let output = git_in(root, arguments);
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// A symbolic link, to a file or to a folder, as git makes one.
fn link(at: &Path, target: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, at).unwrap();
    #[cfg(windows)]
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, at).unwrap();
    } else {
        std::os::windows::fs::symlink_file(target, at).unwrap();
    }
}

/// Stages `path` under this exact name, as a clone of another system could bring it.
fn stage(root: &Path, path: &str, mode: &str, content: &str) {
    let mut child = Command::new("git")
        .args(["hash-object", "-w", "--stdin"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(content.as_bytes())
        .unwrap();
    let blob = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    git(
        root,
        &[
            "-c",
            "core.protectNTFS=false",
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("{mode},{},{path}", blob.trim()),
        ],
    );
}

fn tracked(connector: &GixVersionControl, root: &Path) -> Vec<TrackedPath> {
    connector
        .tracked_below(&root.join(LOCAL_STATE_DIRECTORY))
        .unwrap()
}

#[test]
fn a_tracked_local_state_is_found_in_the_index_and_in_the_tip() {
    isolate!();
    let repository = TestRepository::new();
    let root = repository.root();
    fs::create_dir_all(root.join(LOCAL_STATE_DIRECTORY)).unwrap();
    fs::write(root.join(".precision/state.redb"), "local").unwrap();
    assert_eq!(tracked(&repository.connector, root), []);

    stage(root, ".precision/inputs.json", "100644", "{}");
    let found = tracked(&repository.connector, root);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, ".precision");
    assert!(found[0].in_index && !found[0].in_tip, "{found:?}");

    git(root, &["commit", "-q", "-m", "state"]);
    let found = tracked(&repository.connector, root);
    assert!(found[0].in_index && found[0].in_tip, "{found:?}");

    git(root, &["rm", "-q", "--cached", ".precision/inputs.json"]);
    let found = tracked(&repository.connector, root);
    assert!(!found[0].in_index && found[0].in_tip, "{found:?}");
}

#[test]
fn a_spelling_the_file_system_reads_as_the_folder_is_the_folder() {
    isolate!();
    let repository = TestRepository::new();
    let root = repository.root();
    fs::create_dir_all(root.join(LOCAL_STATE_DIRECTORY)).unwrap();
    stage(root, ".PRECISION/inputs.json", "100644", "{}");
    stage(root, ".precision-notes/kept", "100644", "other");

    let found: Vec<String> = tracked(&repository.connector, root)
        .into_iter()
        .map(|held| held.path)
        .collect();
    // The file system says whether the two names are one folder.
    let same = fs::metadata(root.join(".PRECISION")).is_ok();
    assert_eq!(
        found,
        if same {
            vec![".PRECISION".to_owned()]
        } else {
            Vec::new()
        }
    );
}

#[test]
fn the_repository_above_a_folder_answers_for_it() {
    isolate!();
    let outer = tempfile::tempdir().unwrap();
    git(outer.path(), &["init", "-q"]);
    let below = outer.path().join("sub");
    fs::create_dir_all(below.join(LOCAL_STATE_DIRECTORY)).unwrap();
    stage(outer.path(), "sub/.precision/inputs.json", "100644", "{}");
    let inner = GixVersionControl::initialize(
        &below,
        &RepositorySetup::new("precision merge-driver", LOCAL_STATE_DIRECTORY),
    )
    .unwrap();

    let found = tracked(&inner, &below);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].path, "sub/.precision");
}

#[test]
fn a_link_of_the_user_at_the_local_state_is_not_tracked() {
    isolate!();
    let repository = TestRepository::new();
    let root = repository.root();
    let elsewhere = tempfile::tempdir().unwrap();
    link(&root.join(LOCAL_STATE_DIRECTORY), elsewhere.path());
    assert_eq!(tracked(&repository.connector, root), []);
    // The same link brought by the repository is.
    stage(root, ".precision", "120000", "elsewhere");
    assert_eq!(tracked(&repository.connector, root).len(), 1);
}

#[test]
fn a_checkpoint_reads_no_managed_file_through_a_link() {
    isolate!();
    let repository = TestRepository::new();
    let root = repository.root();
    repository.write("precision/project.json", "{}\n");
    let secret = tempfile::NamedTempFile::new().unwrap();
    fs::write(secret.path(), "private\n").unwrap();
    for managed in [".gitattributes", ".gitignore"] {
        let path = root.join(managed);
        let kept = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        link(&path, secret.path());

        let error = repository
            .connector
            .write_checkpoint(&repository.request())
            .unwrap_err();
        assert!(matches!(error, VersionControlError::Linked(_)), "{error:?}");
        let error = repository.connector.status().unwrap_err();
        assert!(matches!(error, VersionControlError::Linked(_)), "{error:?}");
        let error = GixVersionControl::open(root).unwrap_err();
        assert!(matches!(error, VersionControlError::Linked(_)), "{error:?}");

        fs::remove_file(&path).unwrap();
        fs::write(&path, kept).unwrap();
    }
}

#[test]
fn initialization_creates_nothing_in_a_folder_that_holds_a_linked_project() {
    isolate!();
    let folder = tempfile::tempdir().unwrap();
    let neighbour = tempfile::tempdir().unwrap();
    link(&folder.path().join("precision"), neighbour.path());

    let error = GixVersionControl::initialize(
        folder.path(),
        &RepositorySetup::new("precision merge-driver", LOCAL_STATE_DIRECTORY),
    )
    .unwrap_err();
    assert!(matches!(error, VersionControlError::Linked(_)), "{error:?}");
    assert!(!folder.path().join(".git").exists());
    assert!(!folder.path().join(".gitignore").exists());
}

#[test]
fn a_checkpoint_replaces_a_tracked_link_at_the_project_directory_in_the_index() {
    isolate!();
    let repository = TestRepository::new();
    let root = repository.root();
    stage(root, "precision", "120000", "../neighbour/precision");
    git(root, &["commit", "-q", "-m", "a linked project"]);
    repository.write("precision/project.json", "{}\n");

    let written = repository
        .connector
        .write_checkpoint(&repository.request())
        .unwrap();
    repository.connector.advance(&written).unwrap();

    assert_eq!(
        git(root, &["ls-files", "--stage", "precision"])
            .lines()
            .count(),
        1
    );
    assert_eq!(git(root, &["status", "--porcelain", "precision"]), "");
}

#[cfg(feature = "fault-injection")]
#[test]
fn a_repository_of_another_account_is_refused_whatever_its_own_configuration_says() {
    isolate!();
    let repository = TestRepository::new();
    let root = repository.root();
    let name = root.display().to_string().replace('\\', "/");
    let mut config = fs::OpenOptions::new()
        .append(true)
        .open(root.join(".git/config"))
        .unwrap();
    writeln!(config, "[safe]\n\tdirectory = {name}\n\tdirectory = *").unwrap();
    drop(config);

    let refused = |error: VersionControlError| {
        assert!(
            matches!(&error, VersionControlError::RepositoryNotOwned { path } if path == root),
            "{error:?}"
        );
    };
    refused(GixVersionControl::open_as_foreign(root).unwrap_err());

    let other = tempfile::NamedTempFile::new().unwrap();
    fs::write(other.path(), "[safe]\n\tdirectory = *\n").unwrap();
    let mut config = fs::OpenOptions::new()
        .append(true)
        .open(root.join(".git/config"))
        .unwrap();
    let included = other.path().display().to_string().replace('\\', "/");
    writeln!(config, "[include]\n\tpath = {included}").unwrap();
    drop(config);
    refused(GixVersionControl::open_as_foreign(root).unwrap_err());
    // The same repository owned by this account opens.
    GixVersionControl::open(root).unwrap();
}

/// A repository above a project: the project is the folder `sub`, with a repository of its own.
fn nested() -> (tempfile::TempDir, GixVersionControl) {
    nested_with(&[])
}

/// [`nested`] with the repository above made with `options` of `git init`.
fn nested_with(options: &[&str]) -> (tempfile::TempDir, GixVersionControl) {
    let outer = tempfile::tempdir().unwrap();
    let mut init = vec!["init", "-q"];
    init.extend_from_slice(options);
    git(outer.path(), &init);
    for (key, value) in [
        ("user.name", "Test Person"),
        ("user.email", "test@example.test"),
    ] {
        git(outer.path(), &["config", key, value]);
    }
    let below = outer.path().join("sub");
    fs::create_dir_all(below.join(LOCAL_STATE_DIRECTORY)).unwrap();
    let inner = GixVersionControl::initialize(
        &below,
        &RepositorySetup::new("precision merge-driver", LOCAL_STATE_DIRECTORY),
    )
    .unwrap();
    (outer, inner)
}

#[test]
fn a_tree_above_the_project_that_is_not_one_git_records_refuses_it_by_name() {
    isolate!();
    let (outer, inner) = nested();
    let broken = outer.path().join("broken-tree");
    fs::write(&broken, "not a tree").unwrap();
    let tree = git(
        outer.path(),
        &[
            "hash-object",
            "-w",
            "-t",
            "tree",
            "--literally",
            "broken-tree",
        ],
    );
    let commit = git(outer.path(), &["commit-tree", "-m", "broken", tree.trim()]);
    git(outer.path(), &["update-ref", "HEAD", commit.trim()]);

    let error = inner
        .tracked_below(&outer.path().join("sub").join(LOCAL_STATE_DIRECTORY))
        .unwrap_err();
    assert!(
        matches!(&error, VersionControlError::EnclosingRepository { path, .. }
            if path.file_name() == outer.path().file_name()),
        "{error:?}"
    );
}

#[test]
fn a_damaged_index_above_the_project_is_passed_by_and_that_of_the_project_is_not() {
    isolate!();
    let (outer, inner) = nested();
    let below = outer.path().join("sub");
    fs::write(outer.path().join(".git/index"), "not an index").unwrap();
    assert_eq!(tracked(&inner, &below), []);

    stage(&below, "kept", "100644", "kept");
    fs::write(below.join(".git/index"), "not an index").unwrap();
    let error = inner
        .tracked_below(&below.join(LOCAL_STATE_DIRECTORY))
        .unwrap_err();
    assert!(
        matches!(error, VersionControlError::Git { .. }),
        "{error:?}"
    );
}

/// git refuses such a name on Windows, so the entry is put in the index as another system could record it.
#[cfg(windows)]
#[test]
fn a_name_that_windows_reads_as_the_folder_is_the_folder() {
    isolate!();
    let repository = TestRepository::new();
    let root = repository.root();
    fs::create_dir_all(root.join(LOCAL_STATE_DIRECTORY)).unwrap();
    stage(root, ".precision./inputs.json", "100644", "{}");
    let found = tracked(&repository.connector, root);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].path, ".precision.");
}

#[test]
fn the_index_above_the_project_is_read_when_only_its_references_cannot_be() {
    isolate!();
    let probe = tempfile::tempdir().unwrap();
    if !git_in(probe.path(), &["init", "-q", "--ref-format=reftable"])
        .status
        .success()
    {
        eprintln!(
            "skipped the_index_above_the_project_is_read_when_only_its_references_cannot_be: this git does not know \
             --ref-format=reftable"
        );
        return;
    }
    let (outer, inner) = nested_with(&["--ref-format=reftable"]);
    let below = outer.path().join("sub");
    stage(outer.path(), "sub/.precision/inputs.json", "100644", "{}");

    let found = tracked(&inner, &below);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].in_index && !found[0].in_tip, "{found:?}");
}

#[test]
fn a_repository_above_the_project_with_sha_256_object_names_is_read() {
    isolate!();
    let (outer, inner) = nested_with(&["--object-format=sha256"]);
    let below = outer.path().join("sub");
    stage(outer.path(), "sub/.precision/inputs.json", "100644", "{}");
    git(outer.path(), &["commit", "-q", "-m", "state"]);

    let found = tracked(&inner, &below);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].in_index && found[0].in_tip, "{found:?}");
}

/// Runs `git` with `input` on its standard input and returns what it printed, without its end of line.
fn git_fed(root: &Path, arguments: &[&str], input: &[u8]) -> String {
    let mut child = Command::new("git")
        .args(arguments)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "git {arguments:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Commits a tree that holds a file under each of `names`, and returns the blob they all hold.
/// git writes no such tree from a working tree on every system, and `mktree` records it as it is told.
fn commit_names(root: &Path, names: &[String]) -> String {
    let blob = git_fed(root, &["hash-object", "-w", "--stdin"], b"{}");
    let entries: Vec<u8> = names
        .iter()
        .flat_map(|name| format!("100644 blob {blob}\t{name}\0").into_bytes())
        .collect();
    let tree = git_fed(root, &["mktree", "-z"], &entries);
    let commit = git(root, &["commit-tree", "-m", "names", &tree]);
    git(root, &["update-ref", "HEAD", commit.trim()]);
    blob
}

/// Puts each of `names` in the index, as git of another system writes it.
fn index_names(root: &Path, names: &[String], blob: &str) {
    let repository = gix::open(root).unwrap();
    let id = gix::ObjectId::from_hex(blob.as_bytes()).unwrap();
    let mut index = repository
        .index_from_tree(&repository.empty_tree().id)
        .unwrap();
    for name in names {
        index.dangerously_push_entry(
            gix::index::entry::Stat::default(),
            id,
            gix::index::entry::Flags::empty(),
            gix::index::entry::Mode::FILE,
            gix::bstr::BStr::new(name),
        );
    }
    index.sort_entries();
    index
        .write(
            gix::index::write::Options::default(),
            gix::fs::SharedPermissions::Umask,
        )
        .unwrap();
}

/// Names that Windows reads as whole paths. Those built on `root` lead to its local state, so that the folder would
/// be found tracked, which nothing tracks, if one of them reached the file system.
fn names_that_are_paths(root: &Path) -> Vec<String> {
    let root = root.display().to_string().replace('/', r"\");
    // A `~`, as a short name of the system holds, has a name asked to the file system whatever else it spells.
    let state = format!(r"{root}\no~\..\{LOCAL_STATE_DIRECTORY}");
    vec![
        format!(r"no~\..\{LOCAL_STATE_DIRECTORY}"),
        state.clone(),
        format!(r"\\.\{state}"),
        r"\\localhost\pipe\precision-test~1".to_owned(),
        r"C:precision~1".to_owned(),
    ]
}

#[test]
fn a_recorded_name_that_is_a_path_is_the_name_of_no_entry() {
    isolate!();
    let repository = TestRepository::new();
    let root = repository.root();
    fs::create_dir_all(root.join(LOCAL_STATE_DIRECTORY)).unwrap();
    let names = names_that_are_paths(root);
    let blob = commit_names(root, &names);
    assert_eq!(tracked(&repository.connector, root), []);

    index_names(root, &names, &blob);
    assert_eq!(tracked(&repository.connector, root), []);
}

/// Among names that are paths, a spelling of the folder is still found, in the tip and in the index.
#[cfg(windows)]
#[test]
fn a_spelling_of_the_folder_is_found_beside_names_that_are_paths() {
    isolate!();
    for spelled in [".precision::$INDEX_ALLOCATION", ".precision."] {
        let repository = TestRepository::new();
        let root = repository.root();
        fs::create_dir_all(root.join(LOCAL_STATE_DIRECTORY)).unwrap();
        let mut names = names_that_are_paths(root);
        names.push(spelled.to_owned());
        let blob = commit_names(root, &names);
        index_names(root, &names, &blob);

        let found = tracked(&repository.connector, root);
        assert_eq!(found.len(), 1, "{spelled}: {found:?}");
        assert_eq!(found[0].path, spelled);
        assert!(found[0].in_index && found[0].in_tip, "{found:?}");
    }
}

/// A tracked link is told as the entry it is, and the folder it leads to is never asked about.
#[test]
fn a_tracked_link_at_the_local_state_is_answered_without_being_followed() {
    isolate!();
    let repository = TestRepository::new();
    let root = repository.root();
    stage(root, "kept/inputs.json", "100644", "{}");
    stage(root, ".precision", "120000", "kept");
    fs::create_dir_all(root.join("kept")).unwrap();
    link(&root.join(LOCAL_STATE_DIRECTORY), &root.join("kept"));

    let found: Vec<String> = tracked(&repository.connector, root)
        .into_iter()
        .map(|held| held.path)
        .collect();
    assert_eq!(found, [".precision"]);
}

#[test]
fn a_link_of_the_user_into_what_the_repository_tracks_answers_for_the_folder_it_leads_to() {
    isolate!();
    let repository = TestRepository::new();
    let root = repository.root();
    stage(root, "kept/inputs.json", "100644", "{}");
    fs::create_dir_all(root.join("kept")).unwrap();
    link(&root.join(LOCAL_STATE_DIRECTORY), &root.join("kept"));

    let found: Vec<String> = tracked(&repository.connector, root)
        .into_iter()
        .map(|held| held.path)
        .collect();
    assert_eq!(found, ["kept"]);
}

/// A tree can record a folder under a name that the disk gives to a link of another entry: git leaves no empty folder,
/// so the link stands alone there. Its target is the local state itself, which following it would find tracked.
#[test]
fn a_link_where_a_recorded_folder_would_stand_is_not_followed() {
    isolate!();
    let repository = TestRepository::new();
    let root = repository.root();
    let state = root.join(LOCAL_STATE_DIRECTORY);
    fs::create_dir_all(&state).unwrap();
    let blob = git_fed(root, &["hash-object", "-w", "--stdin"], b"{}");
    let empty = git_fed(root, &["mktree"], b"");
    let entries = format!("120000 blob {blob}\tA~\x00040000 tree {empty}\ta~\0");
    let tree = git_fed(root, &["mktree", "-z"], entries.as_bytes());
    let commit = git(root, &["commit-tree", "-m", "a link and a folder", &tree]);
    git(root, &["update-ref", "HEAD", commit.trim()]);
    link(&root.join("A~"), &state);

    assert_eq!(tracked(&repository.connector, root), []);
}
