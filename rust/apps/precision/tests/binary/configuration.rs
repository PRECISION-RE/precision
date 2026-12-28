//! The layers of the configuration: a flag, then the environment, then the file of the user, then the default.

use std::fs;
use std::path::Path;
use std::process::Output;

use crate::constants::{ADMITTING_SIZE_BOUND_BYTES, INPUT_REFUSAL_BOUND_BYTES};
use crate::support::{BinaryProject, DaemonProcess, stderr};

mod registry;

fn load(project: &BinaryProject, extra: &[&str], environment: &[(&str, &str)]) -> Output {
    let image = project.small_image_path().to_string_lossy().into_owned();
    let mut arguments: Vec<&str> = extra.to_vec();
    arguments.extend(["load", "--path", &image]);
    project
        .command(&arguments)
        .envs(environment.iter().copied())
        .output()
        .unwrap()
}

fn assert_refused_by_the_input_size(output: &Output) {
    assert!(!output.status.success(), "the load must be refused");
    assert!(
        stderr(output).contains("input-size"),
        "the error must name the bound: {}",
        stderr(output)
    );
}

#[test]
fn without_any_layer_the_default_limit_admits_the_input() {
    let project = BinaryProject::new();

    let output = load(&project, &[], &[]);

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn a_flag_lowers_a_bound() {
    let project = BinaryProject::new();

    assert_refused_by_the_input_size(&load(
        &project,
        &["--input-size", INPUT_REFUSAL_BOUND_BYTES],
        &[],
    ));
}

#[test]
fn the_environment_lowers_a_bound() {
    let project = BinaryProject::new();

    assert_refused_by_the_input_size(&load(
        &project,
        &[],
        &[("PRECISION_INPUT_SIZE", INPUT_REFUSAL_BOUND_BYTES)],
    ));
}

#[test]
fn the_file_of_the_user_lowers_a_bound() {
    let project = BinaryProject::new();
    project.write_configuration(&format!("input-size = {INPUT_REFUSAL_BOUND_BYTES}\n"));

    assert_refused_by_the_input_size(&load(&project, &[], &[]));
}

#[test]
fn the_environment_wins_over_the_file() {
    let project = BinaryProject::new();
    project.write_configuration(&format!("input-size = {INPUT_REFUSAL_BOUND_BYTES}\n"));

    let output = load(
        &project,
        &[],
        &[("PRECISION_INPUT_SIZE", ADMITTING_SIZE_BOUND_BYTES)],
    );

    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn a_flag_wins_over_the_environment_and_the_file() {
    let project = BinaryProject::new();
    project.write_configuration(&format!("input-size = {ADMITTING_SIZE_BOUND_BYTES}\n"));

    assert_refused_by_the_input_size(&load(
        &project,
        &["--input-size", INPUT_REFUSAL_BOUND_BYTES],
        &[("PRECISION_INPUT_SIZE", ADMITTING_SIZE_BOUND_BYTES)],
    ));
}

#[test]
fn a_key_of_the_file_that_names_no_setting_is_refused_with_the_names_that_exist() {
    let project = BinaryProject::new();
    project.write_configuration("input-sizes = 100\n");

    let output = project.run(&["status"]);

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("input-sizes"), "{message}");
    assert!(message.contains("input-size"), "{message}");
    assert!(message.contains("log-level"), "{message}");
}

#[test]
fn a_file_that_is_not_toml_is_refused_with_its_path() {
    let project = BinaryProject::new();
    project.write_configuration("input-size = = 1");

    let output = project.run(&["status"]);

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("is malformed"), "{message}");
    assert!(message.contains("configuration.toml"), "{message}");
}

#[test]
fn a_file_named_outright_and_missing_is_refused() {
    let project = BinaryProject::new();
    let missing = project.root().join("absent.toml");

    let output = project.run(&["--config-file", &missing.to_string_lossy(), "status"]);

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("cannot be read"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_negative_or_fractional_limit_in_the_file_is_refused() {
    let project = BinaryProject::new();
    for text in [
        "input-size = -1\n",
        "input-size = 1.5\n",
        "input-size = \"big\"\n",
    ] {
        project.write_configuration(text);

        let output = project.run(&["status"]);

        assert!(!output.status.success(), "{text}");
        assert!(stderr(&output).contains("is malformed"), "{text}");
    }
}

#[test]
fn the_log_level_comes_from_the_same_layers() {
    let project = BinaryProject::new();
    let resolved = "the configuration is resolved";

    let quiet = project.run(&["status"]);
    let by_flag = project.run(&["--log-level", "debug", "status"]);
    project.write_configuration("log-level = \"debug\"\n");
    let by_file = project.run(&["status"]);
    let flag_over_file = project.run(&["--log-level", "off", "status"]);
    let environment_over_file = project
        .command(&["status"])
        .env("PRECISION_LOG_LEVEL", "off")
        .output()
        .unwrap();

    assert!(!stderr(&quiet).contains(resolved), "{}", stderr(&quiet));
    assert!(stderr(&by_flag).contains(resolved), "{}", stderr(&by_flag));
    assert!(stderr(&by_file).contains(resolved), "{}", stderr(&by_file));
    assert!(!stderr(&flag_over_file).contains(resolved));
    assert!(!stderr(&environment_over_file).contains(resolved));
}

#[test]
fn the_startup_line_names_the_file_and_the_settings_that_are_not_defaults() {
    let project = BinaryProject::new();
    project.write_configuration(&format!(
        "input-size = {ADMITTING_SIZE_BOUND_BYTES}\nlog-level = \"warn\"\n"
    ));

    let daemon = DaemonProcess::start_with_environment(
        &project,
        &["--queue-length", "8"],
        &[("PRECISION_PASS_TIME_BUDGET", "60000")],
    );

    let line = daemon.startup_line();
    assert!(
        line.contains(&format!(
            "configuration file: {}",
            project.configuration_file().display()
        )),
        "{line}"
    );
    assert!(line.contains("input-size: file"), "{line}");
    assert!(line.contains("log-level: file"), "{line}");
    assert!(line.contains("queue-length: command line"), "{line}");
    assert!(line.contains("pass-time-budget: environment"), "{line}");
    assert!(!line.contains("entry-count"), "{line}");
}

#[test]
fn short_help_prioritizes_the_listing_and_full_help_keeps_all_limits_together() {
    let project = BinaryProject::new();
    let short = project.succeed(&["list-functions", "-h"]);
    assert!(
        short.contains("--single-page") && short.contains("--input"),
        "{short}"
    );
    assert!(short.contains("--help"), "{short}");
    assert!(!short.contains("--pass-memory"), "{short}");
    let full = project.succeed(&["list-functions", "--help"]);
    let (options, limits) = full.split_once("Resource limits:").unwrap();
    assert!(options.contains("--single-page") && options.contains("--input"));
    assert!(limits.contains("--pass-memory") && limits.contains("PRECISION_PASS_MEMORY"));
}

#[test]
fn a_negative_resource_limit_is_refused_as_the_value_of_that_limit() {
    let project = BinaryProject::new();
    let refused = project.run(&["status", "--pass-memory", "-1"]);
    assert!(!refused.status.success());
    let message = stderr(&refused);
    assert!(
        message.contains("--pass-memory") && message.contains("-1"),
        "{message}"
    );
    assert!(!message.contains("unexpected argument"), "{message}");
}

#[test]
fn every_bound_has_a_flag_and_a_variable_named_after_it() {
    let project = BinaryProject::new();

    let help = project.succeed(&["status", "--help"]);

    for bound in [
        "api-request-size",
        "api-decode-memory",
        "input-size",
        "declared-structure-size",
        "entry-count",
        "pass-memory",
        "queue-length",
        "pass-time-budget",
        "project-file-size",
        "project-record-size",
        "project-record-count",
        "derived-cache-size",
        "derived-cache-count",
        "recursion-depth",
        "decompressed-output",
        "decompression-window",
        "name-nodes",
        "rendered-name",
        "expression-steps",
        "companion-depth",
        "page-entries",
        "query-pattern-size",
        "query-pattern-cache",
        "query-reports",
        "query-report-memory",
        "function-search",
        "function-search-rounds",
    ] {
        assert!(help.contains(&format!("--{bound}")), "--{bound}");
        let variable = format!("PRECISION_{}", bound.replace('-', "_").to_uppercase());
        assert!(help.contains(&variable), "{variable}");
    }
}

#[test]
fn cache_bounds_resolve_file_environment_and_command_line_precedence() {
    let project = BinaryProject::new();
    project.write_configuration("derived-cache-size = 4096\nderived-cache-count = 8\n");
    let environment = [
        ("PRECISION_DERIVED_CACHE_SIZE", "8192"),
        ("PRECISION_DERIVED_CACHE_COUNT", "16"),
    ];
    let arguments = [
        "--derived-cache-size",
        "16384",
        "--derived-cache-count",
        "32",
    ];
    for (extra, variables, origin) in [
        (&[][..], &[][..], "file"),
        (&[][..], &environment[..], "environment"),
        (&arguments[..], &environment[..], "command line"),
    ] {
        let daemon = DaemonProcess::start_with_environment(&project, extra, variables);
        let line = daemon.startup_line();
        for bound in ["derived-cache-size", "derived-cache-count"] {
            assert!(line.contains(&format!("{bound}: {origin}")), "{line}");
        }
    }
}

#[test]
fn the_merge_driver_reads_the_same_layers() {
    let project = BinaryProject::new();
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &[u8]| -> std::path::PathBuf {
        let path = directory.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let base = write("base", &vec![b' '; 4096]);
    let ours = write("ours", &vec![b' '; 4096]);
    let theirs = write("theirs", &vec![b' '; 4096]);

    let output = project
        .command(&[
            "--project-file-size",
            "100",
            "merge-driver",
            path_text(&base),
            path_text(&ours),
            path_text(&theirs),
            "precision/project.json",
        ])
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("project-file-size")
            || stderr(&output).contains("a file cannot be read"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn init_reopening_a_project_applies_the_configured_file_size_bound() {
    let project = BinaryProject::new();

    let output = project.run(&["--project-file-size", "1", "init"]);

    assert!(!output.status.success(), "the manifest exceeds the bound");
    assert!(
        stderr(&output).contains("project-file-size"),
        "{}",
        stderr(&output)
    );
    assert!(project.run(&["init"]).status.success());
}

#[test]
fn init_reopening_a_project_reads_the_file_size_bound_from_the_file() {
    let project = BinaryProject::new();
    project.write_configuration("project-file-size = 1\n");

    let refused = project.run(&["init"]);
    let admitted = project.run(&["--project-file-size", ADMITTING_SIZE_BOUND_BYTES, "init"]);

    assert!(!refused.status.success(), "the manifest exceeds the bound");
    assert!(stderr(&refused).contains("project-file-size"));
    assert!(admitted.status.success(), "{}", stderr(&admitted));
}

fn path_text(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn request_size_budget_resolves_flags_environment_and_persisted_configuration() {
    let project = BinaryProject::new();
    let refused = |output: Output| {
        assert!(!output.status.success());
        assert!(
            stderr(&output).contains("resource_exhausted"),
            "{}",
            stderr(&output)
        );
    };
    refused(project.run(&["--api-request-size", "1", "status"]));
    refused(
        project
            .command(&["status"])
            .env("PRECISION_API_REQUEST_SIZE", "1")
            .output()
            .unwrap(),
    );
    project.write_configuration("api-request-size = 1\napi-decode-memory = 4096\n");
    refused(project.run(&["status"]));
    let environment = project
        .command(&["status"])
        .env("PRECISION_API_REQUEST_SIZE", "2")
        .output()
        .unwrap();
    assert!(environment.status.success(), "{}", stderr(&environment));
    let flag = project
        .command(&["--api-request-size", "2", "status"])
        .env("PRECISION_API_REQUEST_SIZE", "1")
        .output()
        .unwrap();
    assert!(flag.status.success(), "{}", stderr(&flag));
}

#[test]
fn daemon_request_size_budget_is_enforced_for_clients() {
    let project = BinaryProject::new();
    let daemon = DaemonProcess::start(&project, &["--api-request-size", "1"]);
    let refused = project.run(&["--mode", "client", "status"]);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("resource_exhausted"),
        "{}",
        stderr(&refused)
    );
    daemon.kill();
    assert!(project.run(&["status"]).status.success());
}
