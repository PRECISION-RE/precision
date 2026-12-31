//! A build made by cargo alone stores its reports under the digest of its own executable.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Output;

use crate::support::{BinaryProject, stderr};

/// The words of a query that no report of the running build answers.
const NO_REPORT_OF_THIS_BUILD: &str = "this build of the program has no stored report";

/// The executable cargo built for these tests, without package marker.
const PLAIN_BUILD: &str = env!("CARGO_BIN_EXE_precision");

fn run(project: &BinaryProject, executable: &Path, arguments: &[&str]) -> Output {
    let mut all = vec!["--mode", "direct", "--log-level", "debug"];
    all.extend_from_slice(arguments);
    project
        .command_with_executable(executable, &all)
        .output()
        .unwrap()
}

/// The diagnostics of an analysis that succeeds.
fn analyze(project: &BinaryProject, executable: &Path, input: &str) -> String {
    let output = run(
        project,
        executable,
        &["analyze-static", "--input", input, "--view", "summary"],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    stderr(&output)
}

fn search(project: &BinaryProject, executable: &Path, input: &str) -> Output {
    run(
        project,
        executable,
        &["search-strings", "--input", input, "--literal", "error"],
    )
}

fn assert_answered(project: &BinaryProject, executable: &Path, input: &str) {
    let output = search(project, executable, input);
    assert!(output.status.success(), "{}", stderr(&output));
}

/// A copy of the plain build in `directory`, under its own file name.
fn copy_into(directory: &Path) -> std::path::PathBuf {
    let copy = directory.join(Path::new(PLAIN_BUILD).file_name().unwrap());
    fs::copy(PLAIN_BUILD, &copy).unwrap();
    copy
}

#[test]
fn the_commands_of_the_readme_run_on_a_build_made_by_cargo_alone() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    project.succeed(&["sections", "--input", &input]);
    let analyzed = project.succeed(&[
        "--output",
        "json",
        "analyze-static",
        "--input",
        &input,
        "--view",
        "summary",
    ]);
    let analyzed: serde_json::Value = serde_json::from_str(&analyzed).unwrap();
    let summary = &analyzed["summary"];
    assert!(summary["storedReport"].is_object(), "{analyzed}");
    assert!(summary["cache"]["published"].is_object(), "{analyzed}");
    project.succeed(&["search-strings", "--input", &input, "--literal", "error"]);
}

#[test]
fn equal_bytes_read_the_report_of_a_build_and_other_bytes_never_do() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let directory = tempfile::tempdir().unwrap();
    let original = Path::new(PLAIN_BUILD);
    let copy = copy_into(directory.path());

    let fresh = analyze(&project, original, &input);
    assert!(fresh.contains("outcome=Stored"), "{fresh}");
    let copied = analyze(&project, &copy, &input);
    assert!(copied.contains("cache hit accepted"), "{copied}");
    assert_answered(&project, &copy, &input);

    OpenOptions::new()
        .append(true)
        .open(&copy)
        .unwrap()
        .write_all(&[0])
        .unwrap();
    let refused = search(&project, &copy, &input);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains(NO_REPORT_OF_THIS_BUILD),
        "{}",
        stderr(&refused)
    );
    // Stored and not hit: the refused search left no report of these bytes.
    let other = analyze(&project, &copy, &input);
    assert!(other.contains("outcome=Stored"), "{other}");
    assert_answered(&project, &copy, &input);

    let kept = analyze(&project, original, &input);
    assert!(kept.contains("cache hit accepted"), "{kept}");
}

/// The longest path Windows takes without the verbatim prefix.
#[cfg(windows)]
const SHORT_PATH_LIMIT: usize = 260;

#[cfg(windows)]
#[test]
fn a_build_in_a_folder_past_the_short_path_limit_stores_and_reads_its_report() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let directory = tempfile::tempdir().unwrap();
    let mut deep = fs::canonicalize(directory.path()).unwrap();
    while deep.as_os_str().len() <= SHORT_PATH_LIMIT {
        deep.push("a-folder-of-a-deep-build-tree");
    }
    fs::create_dir_all(&deep).unwrap();
    let copy = copy_into(&deep);

    let fresh = analyze(&project, &copy, &input);
    assert!(fresh.contains("outcome=Stored"), "{fresh}");
    assert_answered(&project, &copy, &input);
}

/// The dynamic loader of the GNU C library on this architecture.
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
const DYNAMIC_LOADER: &str = "/lib64/ld-linux-x86-64.so.2";

/// The plain build started by the dynamic loader, as `ld.so program arguments`.
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
fn through_loader(project: &BinaryProject, arguments: &[&str]) -> Output {
    let direct = project.command(arguments);
    let mut command = std::process::Command::new(DYNAMIC_LOADER);
    command
        .env_clear()
        .arg(direct.get_program())
        .args(direct.get_args());
    for (variable, value) in direct.get_envs() {
        if let Some(value) = value {
            command.env(variable, value);
        }
    }
    command.output().unwrap()
}

#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
#[test]
fn a_program_started_by_the_dynamic_loader_stores_no_report_and_names_the_way_out() {
    let project = BinaryProject::new();
    let input = project.load_small_image();

    let analyzed = through_loader(
        &project,
        &[
            "--mode",
            "direct",
            "--output",
            "json",
            "analyze-static",
            "--input",
            &input,
            "--view",
            "summary",
        ],
    );
    let warned = stderr(&analyzed);
    assert!(analyzed.status.success(), "{warned}");
    let analyzed: serde_json::Value = serde_json::from_slice(&analyzed.stdout).unwrap();
    assert!(
        analyzed["summary"]["cache"]["uncached"].is_object(),
        "{analyzed}"
    );
    let way_out = format!("run {PLAIN_BUILD} directly, not through ");
    assert_eq!(warned.matches(&way_out).count(), 1, "{warned}");

    let refused = through_loader(
        &project,
        &[
            "--mode",
            "direct",
            "search-strings",
            "--input",
            &input,
            "--literal",
            "error",
        ],
    );
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("this build stores no report"),
        "{}",
        stderr(&refused)
    );
}
