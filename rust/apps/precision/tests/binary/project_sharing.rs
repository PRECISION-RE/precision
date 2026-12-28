//! Two interfaces must see the same project while a single local process owns it.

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
