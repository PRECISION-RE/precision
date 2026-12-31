//! The steps that lift the refusal of a project that came from somewhere else, as a user types them.
//!
//! Each step is a line the program wrote.
//! A path of a received project can hold anything, so it stands apart as text, and it enters a command only when no
//! shell reads anything else in it.

use std::error::Error;
use std::iter::successors;
use std::path::{Path, PathBuf};

use precision_no_follow::LinkRefused;
use precision_project::ProjectError;
use precision_project_format::constants::LOCAL_STATE_DIRECTORY;
use precision_version_control::{TrackedPath, VersionControlError};

use crate::constants::{BINARY_NAME, INIT_COMMAND};

/// The files and folders of a project that `init` makes when they are missing.
const MADE_BY_INIT: [&str; 4] = [
    ".gitattributes",
    ".gitignore",
    "precision",
    "precision/project.json",
];

/// The punctuation that sh, cmd and PowerShell all leave alone between double quotes.
const PLAIN_PUNCTUATION: &str = " ._-~/\\:()+,=@#'";

/// The punctuation of [`PLAIN_PUNCTUATION`] that git does not read as a pattern either.
const PLAIN_PATHSPEC_PUNCTUATION: &str = " ._-~/()+,=@#'";

/// The steps for a refusal of this family found in the chain of `error`, one a line.
pub(super) fn of(error: &(dyn Error + 'static)) -> Option<Vec<String>> {
    if let Some(refused) = LinkRefused::found_in(error) {
        return Some(for_link(refused));
    }
    successors(Some(error), |&cause| cause.source()).find_map(|cause| {
        match cause.downcast_ref::<ProjectError>() {
            Some(ProjectError::LocalStateTracked { state, tracked }) => {
                return Some(for_tracked_state(state, tracked));
            }
            Some(ProjectError::LocalStateRepository { state }) => {
                return Some(for_repository_state(state));
            }
            _ => {}
        }
        match cause.downcast_ref::<VersionControlError>() {
            Some(VersionControlError::RepositoryNotOwned { path }) => {
                Some(for_foreign_repository(path))
            }
            Some(VersionControlError::EnclosingRepository { path, .. }) => {
                Some(for_enclosing_repository(path))
            }
            Some(VersionControlError::RepositoryEntryBroken { entry, .. }) => {
                Some(for_broken_entry(entry))
            }
            _ => None,
        }
    })
}

fn for_link(refused: &LinkRefused) -> Vec<String> {
    let absolute = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let delete = format!(
        "delete the link itself, not what it leads to: {}",
        absolute(refused.path()).display()
    );
    // What `init` makes anew, when the link stood for one of them.
    let made = refused
        .path()
        .strip_prefix(refused.root())
        .is_ok_and(|relative| MADE_BY_INIT.iter().any(|made| relative == Path::new(made)));
    let next = if made {
        initialize(&absolute(refused.root()))
    } else {
        String::from("then run the command again")
    };
    vec![delete, next]
}

fn for_tracked_state(state: &Path, tracked: &[TrackedPath]) -> Vec<String> {
    let mut steps = vec![set_aside(state)];
    // A link of the user that leads into the repository is all there is to remove: the folder stays tracked.
    let own_link = state.is_symlink() && !tracked.iter().any(|path| names_the_state(state, path));
    if !own_link {
        for repository in repositories(tracked) {
            let held: Vec<&TrackedPath> = tracked
                .iter()
                .filter(|path| path.repository == repository)
                .collect();
            stop_tracking(&repository, &held, &mut steps);
        }
    }
    if !own_link {
        steps.push(String::from(
            "a state you made yourself, committed by mistake, can be moved back now, before the command below",
        ));
    }
    steps.push(initialize(state.parent().unwrap_or(state)));
    steps
}

fn for_repository_state(state: &Path) -> Vec<String> {
    vec![
        set_aside(state),
        String::from(
            "a state you made yourself can be moved back now, without its repository, before the command below",
        ),
        initialize(state.parent().unwrap_or(state)),
    ]
}

/// The first step for a local state that is refused: nothing is deleted before the user knows whose it is.
fn set_aside(state: &Path) -> String {
    format!(
        "set this folder aside, and keep it until you know whether it is yours: {}",
        state.display()
    )
}

/// The commands that make `repository` forget `held`, or the same said in words when a shell could read a path of
/// them as something else.
fn stop_tracking(repository: &Path, held: &[&TrackedPath], steps: &mut Vec<String>) {
    let in_tip: Vec<&TrackedPath> = held.iter().filter(|path| path.in_tip).copied().collect();
    let written = |held: &[&TrackedPath]| pathspecs(held).unwrap_or_else(|| every_state(held));
    if let Some(git) = quoted(repository) {
        let paths = written(held);
        steps.push(format!(
            "stop tracking it: git -C {git} rm -r -q --cached --ignore-unmatch -- {paths}"
        ));
        if !in_tip.is_empty() {
            let paths = written(&in_tip);
            steps.push(format!(
                "then: git -C {git} commit -q -m \"stop tracking the local state\" -- {paths}"
            ));
        }
        return;
    }
    steps.push(format!(
        "stop tracking the paths below, and commit their removal, in this repository: {}",
        repository.display()
    ));
    steps.extend(held.iter().map(|path| format!("path: {}", path.path)));
}

fn for_foreign_repository(path: &Path) -> Vec<String> {
    // git reads the directory with forward slashes on every system.
    let directory = path.display().to_string().replace('\\', "/");
    let trust = quoted(Path::new(&directory)).map_or_else(
        || {
            format!(
                "if you trust what is in it, add this directory to safe.directory in your global git configuration: \
                 {directory}"
            )
        },
        |directory| {
            format!(
                "if you trust what is in it, run: git config --global --add safe.directory {directory}"
            )
        },
    );
    vec![trust, String::from("then run the command again")]
}

fn for_broken_entry(entry: &Path) -> Vec<String> {
    let entry = std::path::absolute(entry).unwrap_or_else(|_| entry.to_path_buf());
    let root = entry.parent().unwrap_or(&entry);
    let mut steps = Vec::new();
    // Without its repository nothing says any more whether a local state beside it was tracked.
    let state = root.join(LOCAL_STATE_DIRECTORY);
    if state.symlink_metadata().is_ok() {
        steps.push(set_aside(&state));
        steps.push(String::from(
            "a state you made yourself can be moved back now, before the command below",
        ));
    }
    steps.push(format!("set this aside, and keep it: {}", entry.display()));
    steps.push(initialize(root));
    steps
}

fn for_enclosing_repository(path: &Path) -> Vec<String> {
    vec![
        format!(
            "move the project out of this repository, or make that repository readable: {}",
            path.display()
        ),
        String::from("then run the command again"),
    ]
}

fn initialize(root: &Path) -> String {
    quoted(root).map_or_else(
        || {
            format!(
                "then run {BINARY_NAME} {INIT_COMMAND} for the project in this folder: {}",
                root.display()
            )
        },
        |root| format!("then run: {BINARY_NAME} --project {root} {INIT_COMMAND}"),
    )
}

/// `path` as one argument of a command line, `None` when sh, cmd or PowerShell would read something else in it.
fn quoted(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    // sh reads two backslashes as one.
    if !is_plain(text, PLAIN_PUNCTUATION) || text.contains(r"\\") {
        return None;
    }
    // A backslash before the closing quote would hide it: the root of a disk is named with a dot after it.
    let dot = if text.ends_with('\\') { "." } else { "" };
    Some(format!("\"{text}{dot}\""))
}

/// The local states of a repository, wherever they stand, in the words of git: what is written for a path that a
/// command line cannot hold. Each of them is one that would be refused.
fn every_state(held: &[&TrackedPath]) -> String {
    let name = LOCAL_STATE_DIRECTORY;
    let mut patterns = Vec::new();
    if held.iter().any(|path| path.folder) {
        patterns.push(format!("\":(top,glob,icase)**/{name}/**\""));
    }
    if held.iter().any(|path| !path.folder) {
        patterns.push(format!("\":(top,glob,icase)**/{name}\""));
    }
    patterns.join(" ")
}

/// The paths as arguments of a git command line, `None` when one of them would be read as something else.
fn pathspecs(paths: &[&TrackedPath]) -> Option<String> {
    paths
        .iter()
        .map(|path| {
            is_plain(&path.path, PLAIN_PATHSPEC_PUNCTUATION).then(|| format!("\"{}\"", path.path))
        })
        .collect::<Option<Vec<_>>>()
        .map(|quoted| quoted.join(" "))
}

fn is_plain(text: &str, punctuation: &str) -> bool {
    text.chars()
        .all(|character| character.is_alphanumeric() || punctuation.contains(character))
}

fn repositories(tracked: &[TrackedPath]) -> Vec<PathBuf> {
    let mut repositories: Vec<PathBuf> =
        tracked.iter().map(|path| path.repository.clone()).collect();
    repositories.dedup();
    repositories
}

/// Whether `path` is the entry of the state itself, and not of a folder that a link at the state leads to.
fn names_the_state(state: &Path, path: &TrackedPath) -> bool {
    let entry = path.path.rsplit('/').next().unwrap_or_default();
    state
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| entry.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use precision_version_control::TrackedPath;

    use super::{for_foreign_repository, for_tracked_state, initialize, quoted};

    fn held(repository: &str, path: &str, in_tip: bool) -> TrackedPath {
        TrackedPath {
            repository: PathBuf::from(repository),
            path: path.to_owned(),
            folder: true,
            in_index: true,
            in_tip,
        }
    }

    fn steps(repository: &str, path: &str, in_tip: bool) -> Vec<String> {
        for_tracked_state(
            &Path::new(repository).join(".precision"),
            &[held(repository, path, in_tip)],
        )
    }

    /// Every line that asks a shell to run something.
    fn commands(steps: &[String]) -> Vec<&str> {
        steps
            .iter()
            .filter(|step| {
                step.contains("git -C ")
                    || step.contains("git config ")
                    || step.contains("--project ")
            })
            .map(String::as_str)
            .collect()
    }

    #[test]
    fn the_first_step_sets_the_folder_aside_and_nothing_offers_to_delete_it() {
        let steps = steps("/work/clone", ".precision", true);
        assert!(steps[0].starts_with("set this folder aside"), "{steps:?}");
        assert!(
            !steps.iter().any(|step| step.contains("delete")),
            "{steps:?}"
        );
        assert_eq!(commands(&steps).len(), 3, "{steps:?}");
        assert!(
            steps[3].starts_with("a state you made yourself"),
            "{steps:?}"
        );
    }

    #[test]
    fn a_path_added_and_not_committed_needs_no_commit() {
        let steps = steps("/work/clone", ".precision", false);
        assert!(
            steps[1].ends_with("rm -r -q --cached --ignore-unmatch -- \".precision\""),
            "{steps:?}"
        );
        assert!(
            !steps.iter().any(|step| step.contains(" commit ")),
            "{steps:?}"
        );
    }

    #[test]
    fn no_command_holds_a_path_a_shell_would_read() {
        for hostile in [
            "/work/tools$(command)",
            "/work/`command`",
            "/work/%PATH%",
            "/work/a\"b",
            "/work/a\nthen run: command",
            "/work/a\u{201d}b",
            "/work/a!b",
            r"\\server\share\clone",
        ] {
            let steps = steps(hostile, ".precision", true);
            assert_eq!(
                commands(&steps),
                Vec::<&str>::new(),
                "{hostile:?}: {steps:?}"
            );
            assert!(quoted(Path::new(hostile)).is_none(), "{hostile:?}");
            assert!(!initialize(Path::new(hostile)).contains("--project"));
            let trust = for_foreign_repository(Path::new(hostile));
            if !hostile.starts_with('\\') {
                assert_eq!(commands(&trust), Vec::<&str>::new(), "{trust:?}");
            }
        }
    }

    #[test]
    fn a_tracked_name_a_shell_or_git_would_read_enters_no_command() {
        for name in [
            ".precision::$INDEX_ALLOCATION",
            "x;$(y)/.precision",
            "caf\u{fffd}/.precision",
        ] {
            let steps = steps("/work/clone", name, true);
            assert!(!steps.iter().any(|step| step.contains(name)), "{steps:?}");
            assert!(
                steps[1].ends_with("--ignore-unmatch -- \":(top,glob,icase)**/.precision/**\""),
                "{steps:?}"
            );
        }
    }

    #[test]
    fn the_root_of_a_disk_keeps_its_closing_quote() {
        assert_eq!(quoted(Path::new(r"P:\")).as_deref(), Some(r#""P:\.""#));
        assert_eq!(
            quoted(Path::new(r"C:\work (2)\é")).as_deref(),
            Some(r#""C:\work (2)\é""#)
        );
    }
}
