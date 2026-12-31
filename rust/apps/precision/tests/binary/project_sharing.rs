//! Two interfaces must see the same project while a single local process owns it.

use std::process::Output;

use precision_binary_model::InputIdentity;
use precision_fixtures::small_image;
use serde_json::json;

use crate::support::{
    BinaryProject, DaemonProcess, McpSession, element, stderr, text_address, unmarked,
};

fn assert_exclusive(project: &BinaryProject) {
    let second = project.run(&["--mode", "direct", "status"]);
    assert!(!second.status.success());
    assert!(
        stderr(&second).contains("another process holds the project"),
        "{}",
        stderr(&second)
    );
}

fn assert_no_endpoint(project: &BinaryProject) {
    let output = project.run(&["--mode", "client", "status"]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("no daemon serves the project"),
        "{}",
        stderr(&output)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_automatic_mcp_owner_and_the_cli_see_each_others_writes_until_stdio_closes() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let base = project.git(&["rev-parse", "HEAD"]);
    let session = McpSession::start(&project, &["--author", "agent"]).await;
    assert_exclusive(&project);
    let status = project.succeed(&["--mode", "client", "status"]);
    assert!(status.contains(&input), "{status}");

    let address = text_address();
    project.succeed(&[
        "--author",
        "reviewer",
        "rename-function",
        "--element-input",
        &input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &address,
        "--new-name",
        "shared_entry",
    ]);
    let visible = session
        .call("annotations", json!({ "element": element(&input) }))
        .await;
    assert_eq!(visible.is_error, Some(false), "{visible:?}");
    let annotations = unmarked(visible.structured_content.unwrap());
    assert_eq!(annotations["primary"]["name"], "shared_entry");

    let edit = session
        .call(
            "comment-address",
            json!({
                "element": element(&input),
                "text": "confirmed by the second reader",
            }),
        )
        .await;
    assert_eq!(edit.is_error, Some(false), "{edit:?}");
    let query = [
        "annotations",
        "--element-input",
        &input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &address,
    ];
    let live = project.succeed(&query);
    assert!(live.contains("confirmed by the second reader"), "{live}");
    session.finish().await;

    assert_ne!(project.git(&["rev-parse", "HEAD"]), base);
    assert_eq!(project.git(&["status", "--porcelain"]), "");
    assert_no_endpoint(&project);
    assert_eq!(project.succeed(&query), live);
    assert_attribution(&project);
}

fn assert_attribution(project: &BinaryProject) {
    let records = std::fs::read_to_string(&project.entity_files()[0]).unwrap();
    let claims: Vec<serde_json::Value> = records
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    for (field, text, author, client) in [
        ("name", "shared_entry", "reviewer", "cli"),
        ("text", "confirmed by the second reader", "agent", "mcp"),
    ] {
        let record = claims
            .iter()
            .find(|row| row["content"]["value"][field] == text)
            .unwrap_or_else(|| panic!("missing {text:?} in {records}"));
        let who = &record["content"]["attribution"];
        assert_eq!(who["author"], author, "{record}");
        assert_eq!(who["client"], client, "{record}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_an_mcp_client_keeps_the_existing_owner_and_its_other_clients() {
    let project = BinaryProject::new();
    let daemon = DaemonProcess::start(&project, &[]);
    let status = project.succeed(&["--mode", "client", "status"]);
    let session = McpSession::start(&project, &[]).await;
    let answer = session.call("status", json!({})).await;
    assert_eq!(answer.is_error, Some(false), "{answer:?}");
    assert_eq!(project.succeed(&["status"]), status);
    session.finish().await;
    assert_eq!(project.succeed(&["--mode", "client", "status"]), status);
    assert_exclusive(&project);
    daemon.kill();
}

#[tokio::test(flavor = "multi_thread")]
async fn explicit_direct_mode_keeps_the_writer_private() {
    let project = BinaryProject::new();
    let session = McpSession::start(&project, &["--mode", "direct"]).await;
    assert_exclusive(&project);
    assert_no_endpoint(&project);
    let refused = project.run(&["status"]);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("another process holds the project"),
        "{}",
        stderr(&refused)
    );
    session.finish().await;
    project.succeed(&["--mode", "direct", "status"]);
}

/// The option that names the folder `project` publishes in, for another project to publish in it too.
fn shared_folder(project: &BinaryProject) -> [String; 2] {
    [
        String::from("--endpoint-directory"),
        project.endpoint_folder().to_string_lossy().into_owned(),
    ]
}

fn run_in(project: &BinaryProject, folder: &[String; 2], arguments: &[&str]) -> Output {
    let mut all: Vec<&str> = folder.iter().map(String::as_str).collect();
    all.extend_from_slice(arguments);
    project.run(&all)
}

async fn session_in(
    project: &BinaryProject,
    folder: &[String; 2],
    arguments: &[&str],
) -> McpSession {
    let mut all: Vec<&str> = folder.iter().map(String::as_str).collect();
    all.extend_from_slice(arguments);
    McpSession::start(project, &all).await
}

/// The input a load names, loaded into `project` by a command that uses `folder`.
fn load_in(project: &BinaryProject, folder: &[String; 2]) -> String {
    let image = project.small_image_path();
    let loaded = run_in(
        project,
        folder,
        &["load", "--path", &image.to_string_lossy()],
    );
    assert!(loaded.status.success(), "{}", stderr(&loaded));
    let answer: serde_json::Value = serde_json::from_slice(&loaded.stdout).unwrap();
    answer["input"].as_str().unwrap().to_owned()
}

fn status_in(project: &BinaryProject, folder: &[String; 2]) -> String {
    let status = run_in(project, folder, &["--mode", "client", "status"]);
    assert!(status.status.success(), "{}", stderr(&status));
    String::from_utf8(status.stdout).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_chosen_folder_serves_two_projects_and_each_command_reaches_its_own() {
    let first = BinaryProject::new();
    let second = BinaryProject::new();
    let unserved = BinaryProject::new();
    let folder = shared_folder(&first);
    let first_session = session_in(&first, &folder, &[]).await;
    let second_session = session_in(&second, &folder, &[]).await;

    let input = load_in(&second, &folder);
    assert!(status_in(&second, &folder).contains(&input));
    assert!(!status_in(&first, &folder).contains(&input));
    let refused = run_in(&unserved, &folder, &["--mode", "client", "status"]);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("no daemon serves the project"),
        "{}",
        stderr(&refused)
    );

    second_session.finish().await;
    first_session.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_that_publishes_no_address_is_never_answered_by_another_one() {
    let served = BinaryProject::new();
    let kept = BinaryProject::new();
    let folder = shared_folder(&served);
    let served_session = session_in(&served, &folder, &[]).await;
    let kept_session = session_in(&kept, &folder, &["--mode", "direct"]).await;

    let image = kept.small_image_path();
    let refused = run_in(
        &kept,
        &folder,
        &["load", "--path", &image.to_string_lossy()],
    );

    assert!(
        !refused.status.success(),
        "{}",
        String::from_utf8_lossy(&refused.stdout)
    );
    assert_eq!(refused.stdout, b"");
    assert!(
        stderr(&refused).contains("another process holds the project"),
        "{}",
        stderr(&refused)
    );
    assert!(
        stderr(&refused).contains("no daemon serves the project"),
        "{}",
        stderr(&refused)
    );
    kept_session.finish().await;
    served_session.finish().await;
    let held_by_the_other = served.succeed(&["--mode", "direct", "status"]);
    let input = InputIdentity::of_content(&small_image()).to_string();
    assert!(!held_by_the_other.contains(&input), "{held_by_the_other}");
}

#[test]
fn a_relative_chosen_folder_is_read_from_where_each_command_runs() {
    let project = BinaryProject::new();
    let here = project.endpoint_folder();
    let relative = ["--endpoint-directory", "relative"];
    let status = [relative[0], relative[1], "--mode", "client", "status"];
    let daemon = DaemonProcess::start_from(&project, here, &relative);

    let reached = project.command(&status).current_dir(here).output().unwrap();
    let elsewhere = project
        .command(&status)
        .current_dir(project.root())
        .output()
        .unwrap();
    daemon.kill();

    assert!(reached.status.success(), "{}", stderr(&reached));
    assert!(!elsewhere.status.success());
    assert!(
        stderr(&elsewhere).contains("no daemon serves the project"),
        "{}",
        stderr(&elsewhere)
    );
}

#[test]
fn the_folder_of_the_project_chosen_for_its_address_serves_and_keeps_its_files() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let before = project.git(&["status", "--porcelain"]);
    let own = project.root().to_string_lossy().into_owned();
    let daemon = DaemonProcess::start(&project, &["--endpoint-directory", &own]);

    let status = project.succeed(&["--endpoint-directory", &own, "--mode", "client", "status"]);
    daemon.kill();

    assert!(status.contains(&input), "{status}");
    let after = project.git(&["status", "--porcelain"]);
    // What appears is the address folder alone, named by the 64 hexadecimal digits of the project key.
    let other_changes: Vec<_> = after
        .lines()
        .filter(|line| !before.lines().any(|known| known == *line))
        .filter(|line| {
            !line.strip_prefix("?? ").is_some_and(|name| {
                name.len() > 64 && name.chars().take(64).all(|digit| digit.is_ascii_hexdigit())
            })
        })
        .collect();
    assert!(other_changes.is_empty(), "{after}");
    assert_eq!(project.git(&["diff", "--stat"]), "");
}

#[test]
fn a_failed_automatic_bind_leaves_no_listener_or_writer_and_keeps_stdout_for_mcp() {
    let project = BinaryProject::new();
    let file = project.configuration_file();
    let failure = project.run(&["--endpoint-directory", &file.to_string_lossy(), "mcp"]);
    assert!(!failure.status.success());
    assert_eq!(failure.stdout, b"");
    assert!(stderr(&failure).contains("daemon"), "{}", stderr(&failure));
    assert_no_endpoint(&project);
    project.succeed(&["--mode", "direct", "status"]);
}
