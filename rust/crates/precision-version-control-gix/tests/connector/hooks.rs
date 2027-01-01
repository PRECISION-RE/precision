//! The commit hooks gix does not run, which the connector runs as git does.

use std::fs;
use std::path::Path;

use precision_version_control::{VersionControl, VersionControlError};

use crate::common::{TestRepository, populate};

fn install_hook(repository: &TestRepository, name: &str, script: &str) {
    let path = repository.root().join(".git").join("hooks").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, script).unwrap();
    make_executable(&path);
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) {}

#[test]
fn a_pre_commit_hook_that_fails_refuses_the_checkpoint_naming_the_hook_and_moves_nothing() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    install_hook(
        &repository,
        "pre-commit",
        "#!/bin/sh\necho 'not today' >&2\nexit 3\n",
    );

    let error = repository
        .connector
        .write_checkpoint(&repository.request())
        .unwrap_err();

    let VersionControlError::HookRefused {
        hook,
        status,
        output,
    } = error
    else {
        panic!("a refusing hook expected");
    };
    assert_eq!(hook, "pre-commit");
    assert_eq!(status, Some(3));
    assert!(output.contains("not today"), "{output}");
    assert_eq!(repository.connector.tip().unwrap(), None);
}

#[test]
fn the_work_the_hook_refused_stays_in_the_tree_and_a_later_checkpoint_succeeds() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    install_hook(&repository, "pre-commit", "#!/bin/sh\nexit 1\n");
    repository
        .connector
        .write_checkpoint(&repository.request())
        .unwrap_err();
    assert!(repository.root().join("precision/project.json").exists());

    fs::remove_file(repository.root().join(".git/hooks/pre-commit")).unwrap();
    repository.checkpoint(&repository.request());

    repository.assert_sound_and_clean();
}

#[test]
fn a_commit_msg_hook_sees_the_message_file_and_may_refuse() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    install_hook(
        &repository,
        "commit-msg",
        "#!/bin/sh\ngrep -q 'Precision-Journal-Range' \"$1\" || exit 7\nexit 9\n",
    );

    let error = repository
        .connector
        .write_checkpoint(&repository.request())
        .unwrap_err();

    assert!(matches!(
        error,
        VersionControlError::HookRefused { ref hook, status: Some(9), .. } if hook == "commit-msg"
    ));
}

#[test]
fn a_post_commit_hook_runs_once_the_branch_has_moved() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let marker = repository.directory.path().join("post-commit-ran");
    install_hook(
        &repository,
        "post-commit",
        &format!(
            "#!/bin/sh\ngit rev-parse HEAD > \"{}\"\n",
            marker.to_string_lossy().replace('\\', "/")
        ),
    );

    let written = repository.checkpoint(&repository.request());

    let seen = fs::read_to_string(&marker).unwrap();
    assert_eq!(seen.trim(), written.commit().as_str());
}

#[test]
fn a_repository_without_hooks_runs_none() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    repository.checkpoint(&repository.request());
    repository.assert_sound_and_clean();
}

#[test]
fn hooks_are_found_in_the_configured_hooks_directory() {
    isolate!();
    let repository = TestRepository::new();
    populate(&repository);
    let directory = repository.root().join("custom-hooks");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join("pre-commit"), "#!/bin/sh\nexit 5\n").unwrap();
    make_executable(&directory.join("pre-commit"));
    repository.git_output(&["config", "core.hooksPath", "custom-hooks"]);
    let connector =
        precision_version_control_gix::GixVersionControl::open(repository.root()).unwrap();

    let error = connector
        .write_checkpoint(&repository.request())
        .unwrap_err();

    assert!(matches!(
        error,
        VersionControlError::HookRefused {
            status: Some(5),
            ..
        }
    ));
}
