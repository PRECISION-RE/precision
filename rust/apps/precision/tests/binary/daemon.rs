//! The daemon: it states its configuration, holds the project alone and serves the commands of other processes.

use precision_transport::EndpointDirectory;

use crate::support::{
    BinaryProject, DaemonProcess, EndpointDirectoryCleanup, stderr, text_address,
};

#[test]
fn the_startup_line_states_the_version_and_where_each_option_came_from() {
    let project = BinaryProject::new();

    let daemon = DaemonProcess::start_with_environment(
        &project,
        &["--client", "console"],
        &[("PRECISION_AUTHOR", "carol")],
    );

    let line = daemon.startup_line();
    assert!(line.contains(env!("CARGO_PKG_VERSION")), "{line}");
    assert!(line.contains("project: command line"), "{line}");
    assert!(line.contains("client: command line"), "{line}");
    assert!(line.contains("author: environment"), "{line}");
    assert!(line.contains("mode: default"), "{line}");
}

#[test]
fn a_daemon_that_cannot_start_exits_with_a_failure_and_says_why() {
    let directory = tempfile::tempdir().unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_precision"))
        .arg("--project")
        .arg(directory.path())
        .arg("daemon")
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("is not a Precision project"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_daemon_test_fixture_refuses_startup_eof() {
    let project = BinaryProject::new();
    project.write_configuration("invalid configuration");

    let outcome = std::panic::catch_unwind(|| DaemonProcess::start(&project, &[]));

    assert!(outcome.is_err());
}

#[test]
fn a_second_daemon_on_a_held_project_is_refused() {
    let project = BinaryProject::new();
    let daemon = DaemonProcess::start(&project, &[]);

    let second = project.run(&["daemon"]);

    assert!(!second.status.success());
    assert!(
        stderr(&second).contains("another process holds the project"),
        "{}",
        stderr(&second)
    );
    drop(daemon);
}

#[test]
fn by_default_the_endpoint_record_is_published_outside_the_project_tree() {
    let project = BinaryProject::new().in_private_location();
    let directory = EndpointDirectory::of_project(project.root()).unwrap();
    let cleanup = EndpointDirectoryCleanup::new(&directory);
    let record = directory.path().join("endpoint.json");
    eprintln!(
        "default endpoint test target: project={}, record={}",
        project.root().display(),
        record.display()
    );
    let daemon = DaemonProcess::start(&project, &[]);
    let daemon_process = daemon.process_id();
    eprintln!(
        "default endpoint test: project={}, record={}, daemon_process={}",
        project.root().display(),
        record.display(),
        daemon_process
    );
    let published = record.is_file();
    let status = project.run(&["--mode", "client", "status"]);
    daemon.kill();
    eprintln!("default endpoint test: terminated daemon_process={daemon_process}");
    cleanup.close().unwrap();

    assert!(status.status.success(), "{}", stderr(&status));
    assert!(published, "{}", record.display());
    assert!(!record.starts_with(project.root()));
    assert!(!project.root().join(".precision").join("endpoint").exists());
    let status = String::from_utf8(status.stdout).unwrap();
    assert!(status.contains("trackingLevel"), "{status}");
}

#[test]
fn a_second_process_is_refused_for_writing_and_a_direct_command_then_works_as_a_client() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let address = text_address();
    let daemon = DaemonProcess::start(&project, &[]);

    let refused = project.run(&["--mode", "direct", "status"]);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("another process holds the project"),
        "{}",
        stderr(&refused)
    );

    let status = project.succeed(&["status"]);
    assert!(status.contains(&input), "{status}");
    project.succeed(&[
        "rename-function",
        "--element-input",
        &input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &address,
        "--new-name",
        "served_name",
    ]);
    daemon.kill();

    let files = project.entity_files();
    assert_eq!(files.len(), 1, "{files:?}");
    let line = std::fs::read_to_string(&files[0]).unwrap();
    assert!(line.contains("served_name"), "{line}");
}

#[test]
fn the_client_of_a_daemon_that_is_gone_is_told_that_the_endpoint_cannot_be_reached() {
    let project = BinaryProject::new();
    DaemonProcess::start(&project, &[]).kill();

    let output = project.run(&["--mode", "client", "status"]);

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(
        message.contains("is published but cannot be reached"),
        "{message}"
    );
    assert_eq!(
        message.matches("the request was not sent").count(),
        1,
        "{message}"
    );
    assert!(!message.contains("may have been made"), "{message}");
}

#[test]
fn a_client_with_no_daemon_is_told_that_no_daemon_serves_the_project() {
    let project = BinaryProject::new();

    let output = project.run(&["--mode", "client", "status"]);

    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(
        message.contains("no daemon serves the project"),
        "{message}"
    );
    assert_eq!(
        message.matches("the request was not sent").count(),
        1,
        "{message}"
    );
    assert!(!message.contains("may have been made"), "{message}");
}
