//! The steps that lift the refusal of a project that came from somewhere else, as a user types them.
//!
//! Each step is a line the program wrote.
//! A path of a received project can hold anything, so it stands apart as text, and it enters a command only when no
//! shell reads anything else in it and the terminal shows every character of it. A path that no line holds exactly is
//! told in words.
//! The command prompt of Windows runs a program of the folder it stands in before an installed one, so no step sends a
//! user of it into a received folder.

use std::error::Error;
use std::iter::successors;
use std::path::{Path, PathBuf};

use precision_no_follow::LinkRefused;
use precision_project::ProjectError;
use precision_project_format::constants::LOCAL_STATE_DIRECTORY;
use precision_version_control::{TrackedPath, VersionControlError};

use crate::constants::{BINARY_NAME, INIT_COMMAND};
use crate::output::{exactly, written};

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
        written(&absolute(refused.path()))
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
        written(state)
    )
}

/// The commands that make `repository` forget `held`, or the same said in words when a shell could read a path of
/// them as something else, or when no command can name the repository without running from it on Windows.
fn stop_tracking(repository: &Path, held: &[&TrackedPath], steps: &mut Vec<String>) {
    let in_tip: Vec<&TrackedPath> = held.iter().filter(|path| path.in_tip).copied().collect();
    let arguments = |held: &[&TrackedPath]| pathspecs(held).unwrap_or_else(|| every_state(held));
    let folder = written(repository);
    let git = match quoted(repository) {
        Some(repository) => format!("git -C {repository}"),
        // No line holds the folder. A shell of Unix runs no program of the folder it stands in, so the commands can
        // be typed there; those of Windows would.
        None if cfg!(unix) && folder != repository.to_string_lossy() => {
            steps.push(format!("go to this folder in a terminal: {folder}"));
            String::from("git")
        }
        None => {
            steps.push(format!(
                "stop tracking the paths below, and commit their removal, in this repository: {folder}"
            ));
            // A path the line would not show as it is, or whose bytes are no text, names nothing once written.
            let shown = |path: &&TrackedPath| {
                exactly(Some(&path.path))
                    .is_some_and(|text| !text.contains(char::REPLACEMENT_CHARACTER))
            };
            if held.iter().all(shown) {
                steps.extend(held.iter().map(|path| format!("path: {}", path.path)));
            } else {
                steps.push(format!(
                    "path: every file and folder named {LOCAL_STATE_DIRECTORY} that git tracks there"
                ));
            }
            return;
        }
    };
    let paths = arguments(held);
    steps.push(format!(
        "stop tracking it: {git} rm -r -q --cached --ignore-unmatch -- {paths}"
    ));
    if !in_tip.is_empty() {
        let paths = arguments(&in_tip);
        steps.push(format!(
            "then: {git} commit -q -m \"stop tracking the local state\" -- {paths}"
        ));
    }
}

fn for_foreign_repository(path: &Path) -> Vec<String> {
    let again = String::from("then run the command again");
    let folder = written(path);
    if folder != path.to_string_lossy() {
        // A shell of Unix gives the bytes of its folder to git, which no line of the terminal gives back.
        return if cfg!(unix) {
            vec![
                format!("go to this folder in a terminal: {folder}"),
                String::from(
                    "if you trust what is in it, run: git config --global --add safe.directory \"$PWD\"",
                ),
                String::from("then go back to where you were, and run the command again"),
            ]
        } else {
            vec![
                format!(
                    "if you trust what is in it, add its path to safe.directory in your global git configuration, as \
                     the file manager copies it, with each \\ written as /: {folder}"
                ),
                again,
            ]
        };
    }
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
    vec![trust, again]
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
    steps.push(format!("set this aside, and keep it: {}", written(&entry)));
    steps.push(initialize(root));
    steps
}

fn for_enclosing_repository(path: &Path) -> Vec<String> {
    vec![
        format!(
            "move the project out of this repository, or make that repository readable: {}",
            written(path)
        ),
        String::from("then run the command again"),
    ]
}

fn initialize(root: &Path) -> String {
    quoted(root).map_or_else(
        || {
            format!(
                "then run {BINARY_NAME} {INIT_COMMAND} with --project naming this folder: {}",
                written(root)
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

/// Whether `text` is shown as it is and every shell leaves its characters alone between double quotes.
/// A character the terminal writes out can be a letter, which a command would then hold as another name.
fn is_plain(text: &str, punctuation: &str) -> bool {
    exactly(Some(text)).is_some()
        && text
            .chars()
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

    use super::{
        for_enclosing_repository, for_foreign_repository, for_tracked_state, initialize, quoted,
        set_aside,
    };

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

    /// Every line that asks a shell to run something with a path of the machine in it.
    fn commands(steps: &[String]) -> Vec<&str> {
        steps
            .iter()
            .filter(|step| {
                (step.contains("git -C ")
                    || step.contains("git config ")
                    || step.contains("--project \""))
                    && !step.ends_with("\"$PWD\"")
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
            "/work/a\u{3164}b",
            r"\\server\share\clone",
        ] {
            let steps = steps(hostile, ".precision", true);
            assert_eq!(
                commands(&steps),
                Vec::<&str>::new(),
                "{hostile:?}: {steps:?}"
            );
            assert!(quoted(Path::new(hostile)).is_none(), "{hostile:?}");
            assert!(!initialize(Path::new(hostile)).contains("--project \""));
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
    fn a_path_no_line_holds_is_told_in_words_and_sends_no_command_prompt_into_it() {
        // A character that drives the terminal, and one the language counts as a letter.
        for repository in ["/work/a\u{202e}b", "/work/a\u{3164}b"] {
            let tracked = steps(repository, ".precision", true);
            let path = Path::new(repository);
            for steps in [
                tracked.clone(),
                for_foreign_repository(path),
                for_enclosing_repository(path),
                vec![initialize(path), set_aside(path)],
            ] {
                assert!(
                    steps.iter().any(|step| step.contains("from the folder ")),
                    "{steps:?}"
                );
                assert!(
                    !steps
                        .iter()
                        .any(|step| step.contains("git -C ") || step.contains("--project \"")),
                    "{steps:?}"
                );
                // A command typed in the folder names no program of it on Unix alone.
                if cfg!(windows) {
                    assert!(
                        !steps
                            .iter()
                            .any(|step| step.starts_with("go to this folder")
                                || step.contains("run: git ")
                                || step.starts_with("stop tracking it: ")),
                        "{steps:?}"
                    );
                }
            }
            // The user a step moved is told to go back; the words for git say which slash it takes.
            let trust = for_foreign_repository(path);
            if cfg!(unix) {
                assert_eq!(
                    trust.last().map(String::as_str),
                    Some("then go back to where you were, and run the command again"),
                    "{trust:?}"
                );
            } else {
                assert!(trust[0].contains(r"with each \ written as /"), "{trust:?}");
            }
            if cfg!(unix) {
                assert!(
                    tracked
                        .iter()
                        .any(|step| step.starts_with("stop tracking it: git rm ")),
                    "{tracked:?}"
                );
            }
        }
    }

    #[test]
    fn a_tracked_path_the_terminal_would_write_out_enters_no_command_and_no_list() {
        let name = "a\u{3164}b/.precision";
        let quoted_repository = steps("/work/clone", name, true);
        assert!(
            !quoted_repository.iter().any(|step| step.contains(name)),
            "{quoted_repository:?}"
        );
        // A repository a shell would read takes the words, whose list names no path the line would not show.
        let read_by_a_shell = steps("/work/$(x)", name, true);
        assert!(
            read_by_a_shell
                .iter()
                .any(|step| step.starts_with("path: every file and folder named .precision")),
            "{read_by_a_shell:?}"
        );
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
