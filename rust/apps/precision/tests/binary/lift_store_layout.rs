//! The lift of the store layout as the operator meets it: the refusal names its remedy, and the command lifts it.

use precision_binary_model::InputIdentity;
use precision_store::{Store, StoreWriter, TableName};
use precision_store_redb::RedbStore;

use crate::support::{BinaryProject, DaemonProcess, stderr};

/// Key of the layout selector in the journal state table.
const LAYOUT_SELECTOR: &[u8] = b"layout-selector";

/// Damages the layout selector of the project, a store this binary refuses to open.
fn refuse(project: &BinaryProject) {
    let store = RedbStore::open(&project.root().join(".precision").join("state.redb")).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .put(TableName::new("state").unwrap(), LAYOUT_SELECTOR, &[1])
        .unwrap();
    writer.commit().unwrap();
}

#[test]
fn a_refused_project_names_the_lift_and_the_lift_makes_it_open_again() {
    let project = BinaryProject::new();
    refuse(&project);

    let refused = project.run(&["status"]);
    assert!(!refused.status.success());
    let message = stderr(&refused);
    assert!(message.contains("refused unchanged"), "{message}");
    assert!(message.contains("precision lift-store-layout"), "{message}");

    let lifted = project.run(&["lift-store-layout"]);
    assert!(lifted.status.success(), "{}", stderr(&lifted));
    let report = String::from_utf8(lifted.stdout).unwrap();
    let answer: serde_json::Value = serde_json::from_str(&report)
        .unwrap_or_else(|error| panic!("the answer is one JSON document ({error}): {report}"));
    assert!(answer.get("ordinal").is_some(), "{report}");

    let status = project.run(&["status"]);
    assert!(status.status.success(), "{}", stderr(&status));
}

/// A command that opens the store itself tells a refused layout as the others do, not a daemon that is not there.
#[test]
fn discard_report_on_a_refused_project_names_the_layout_and_the_lift() {
    let project = BinaryProject::new();
    refuse(&project);
    let identity = InputIdentity::of_content(b"no report").to_string();

    let refused = project.run(&[
        "discard-report",
        "--publication",
        &identity,
        "--content",
        &identity,
    ]);

    assert!(!refused.status.success());
    let message = stderr(&refused);
    assert!(message.contains("refused unchanged"), "{message}");
    assert!(message.contains("precision lift-store-layout"), "{message}");
    assert!(!message.contains("daemon"), "{message}");
    let lifted = project.run(&["lift-store-layout"]);
    assert!(lifted.status.success(), "{}", stderr(&lifted));
}

/// Runs `status` until it succeeds, for the moment between a lift and the opening of the project over the store.
fn status_when_open(project: &BinaryProject) -> std::process::Output {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let output = project.run(&["status"]);
        if output.status.success() || std::time::Instant::now() > deadline {
            return output;
        }
        let message = stderr(&output);
        assert!(
            message.contains("project is opening"),
            "between the lift and the opening only that answer is legitimate: {message}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn json(output: &std::process::Output) -> serde_json::Value {
    assert!(output.status.success(), "{}", stderr(output));
    serde_json::from_slice(&output.stdout).unwrap()
}

/// The stored record of the lift with the given ordinal, as JSON; read by the tests of the MCP surface.
#[cfg(feature = "mcp")]
fn lift_record(project: &BinaryProject, ordinal: u64) -> serde_json::Value {
    use precision_store::StoreRead as _;
    let store = RedbStore::open(&project.root().join(".precision").join("state.redb")).unwrap();
    let key = [b"store-layout-lift/".as_slice(), &ordinal.to_be_bytes()].concat();
    let value = store
        .read()
        .unwrap()
        .get(TableName::new("state").unwrap(), &key)
        .unwrap()
        .expect("the lift is recorded");
    serde_json::from_slice(&value).unwrap()
}

// L-T1, L-T2, L-T3 and L-T7: a daemon on a refused store binds, answers the typed refusal for the store and for every
// project operation, and lifts the refusal for a client without a restart.
#[test]
fn a_daemon_on_a_refused_project_serves_the_typed_refusal_and_lifts_it_without_a_restart() {
    let project = BinaryProject::new();
    refuse(&project);

    let daemon = DaemonProcess::start(&project, &[]);

    assert!(
        daemon.startup_line().contains("layout-selector"),
        "{}",
        daemon.startup_line()
    );
    let admission = json(&project.run(&["get-store-admission"]));
    assert_eq!(admission["refused"]["kind"], "layout-selector");
    assert!(
        admission["refused"]["remedy"]
            .as_str()
            .is_some_and(|remedy| remedy.contains("precision lift-store-layout")),
        "{admission}"
    );
    let refused = project.run(&["status"]);
    assert!(!refused.status.success());
    let message = stderr(&refused);
    assert!(message.contains("refused unchanged"), "{message}");
    assert!(message.contains("precision lift-store-layout"), "{message}");

    let lifted = json(&project.run(&["lift-store-layout"]));
    assert_eq!(lifted["ordinal"], "1");

    let status = status_when_open(&project);
    assert!(status.status.success(), "{}", stderr(&status));
    let admission = json(&project.run(&["get-store-admission"]));
    assert!(admission.get("admitted").is_some(), "{admission}");
    drop(daemon);
}

// L-T9 (S-1): the daemon re-admits the store in process. A direct open that races the re-admission, or comes after
// it, meets the daemon's lock: it is told another process holds the project, and never opens the store.
#[test]
fn a_direct_open_racing_the_readmission_never_takes_the_store() {
    let project = BinaryProject::new();
    refuse(&project);
    let daemon = DaemonProcess::start(&project, &[]);
    json(&project.run(&["lift-store-layout"]));

    for _ in 0..20 {
        let direct = project.run(&["--mode", "direct", "status"]);
        assert!(!direct.status.success(), "a direct open took the store");
        let message = stderr(&direct);
        assert!(
            message.contains("another process holds the project"),
            "{message}"
        );
        assert!(!message.contains("refused unchanged"), "{message}");
    }
    assert!(status_when_open(&project).status.success());
    drop(daemon);
}

#[cfg(feature = "mcp")]
mod mcp {
    use serde_json::json;

    use super::{BinaryProject, refuse, stderr};
    use crate::support::{McpSession, text_of};

    // L-T4a: an MCP lift under the default origin, a language model decision, is refused and the store is unchanged.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_mcp_lift_under_the_default_origin_is_refused_and_the_store_stays_refused() {
        let project = BinaryProject::new();
        refuse(&project);
        let session = McpSession::start(&project, &[]).await;

        let admission = session.call("get-store-admission", json!({})).await;
        assert_eq!(admission.is_error, Some(false), "{admission:?}");
        assert_eq!(
            admission.structured_content.as_ref().unwrap()["refused"]["kind"],
            "layout-selector"
        );
        let status = session.call("status", json!({})).await;
        assert_eq!(status.is_error, Some(true), "{status:?}");
        assert!(
            text_of(&status).contains("precision lift-store-layout"),
            "{status:?}"
        );
        let lift = session.call("lift-store-layout", json!({})).await;
        assert_eq!(lift.is_error, Some(true), "{lift:?}");
        assert!(
            text_of(&lift).contains("needs a human decision"),
            "{lift:?}"
        );
        session.finish().await;

        assert!(!project.run(&["status"]).status.success());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_cli_can_lift_the_store_held_by_mcp_and_both_clients_see_the_open_project() {
        let project = BinaryProject::new();
        refuse(&project);
        let session = McpSession::start(&project, &[]).await;
        let before = super::json(&project.run(&["--mode", "client", "get-store-admission"]));
        assert_eq!(before["refused"]["kind"], "layout-selector");
        let lifted = super::json(&project.run(&["lift-store-layout"]));
        assert_eq!(lifted["ordinal"], "1");
        let status = super::status_when_open(&project);
        assert!(status.status.success(), "{}", stderr(&status));
        let answer = session.call("status", json!({})).await;
        assert_eq!(answer.is_error, Some(false), "{answer:?}");
        let after = super::json(&project.run(&["--mode", "client", "get-store-admission"]));
        assert!(after.get("admitted").is_some(), "{after}");
        session.finish().await;
        project.succeed(&["--mode", "direct", "status"]);
    }

    // A session that owns the project switches to it after its own lift, with or without a listener.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_mcp_session_serves_the_project_after_its_own_lift() {
        for arguments in [&[][..], &["--mode", "direct"][..]] {
            check_mcp_lift(arguments).await;
        }
    }

    async fn check_mcp_lift(arguments: &[&str]) {
        let project = BinaryProject::new();
        refuse(&project);
        let session = McpSession::start(&project, arguments).await;
        let lift = session
            .call_with_meta(
                "lift-store-layout",
                json!({}),
                json!({ "precision/attribution": { "decisionOrigin": "human" } }),
            )
            .await;
        assert_eq!(lift.is_error, Some(false), "{lift:?}");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let status = loop {
            let status = session.call("status", json!({})).await;
            if status.is_error == Some(false) || std::time::Instant::now() > deadline {
                break status;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        };
        assert_eq!(
            status.is_error,
            Some(false),
            "the session still answers: {}",
            text_of(&status)
        );
        session.finish().await;
    }

    // Standard output carries the protocol alone: after the session's own lift, every line it wrote is one JSON-RPC
    // message, the notice of the readmission included.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_standard_output_of_a_session_that_lifted_is_json_rpc_alone() {
        use std::process::Stdio;
        use std::time::{Duration, Instant};
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let project = BinaryProject::new();
        refuse(&project);
        let mut child = tokio::process::Command::from(project.command(&["mcp"]))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut seen: Vec<String> = Vec::new();
        let send = |message: serde_json::Value| format!("{message}\n").into_bytes();
        stdin
            .write_all(&send(
                json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
                    "protocolVersion":"2025-11-25","capabilities":{},
                    "clientInfo":{"name":"raw-stdout-test","version":"1"}
                }}),
            ))
            .await
            .unwrap();
        stdin
            .write_all(&send(
                json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            ))
            .await
            .unwrap();
        stdin
            .write_all(&send(
                json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
                    "name":"lift-store-layout","arguments":{},
                    "_meta":{"precision/attribution":{"decisionOrigin":"human"}}
                }}),
            ))
            .await
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut next = 3;
        let served = loop {
            stdin
                .write_all(&send(
                    json!({"jsonrpc":"2.0","id":next,"method":"tools/call","params":{
                        "name":"status","arguments":{}
                    }}),
                ))
                .await
                .unwrap();
            let answer = loop {
                let line = tokio::time::timeout(Duration::from_secs(20), lines.next_line())
                    .await
                    .expect("the session answers")
                    .unwrap()
                    .expect("the session keeps its standard output open");
                seen.push(line.clone());
                if let Ok(message) = serde_json::from_str::<serde_json::Value>(&line)
                    && message["id"] == next
                {
                    break message;
                }
            };
            next += 1;
            if answer["result"]["isError"] == false || Instant::now() > deadline {
                break answer;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        assert_eq!(served["result"]["isError"], false, "{served}");
        drop(stdin);
        while let Some(line) = lines.next_line().await.unwrap() {
            seen.push(line);
        }
        for line in &seen {
            let message: serde_json::Value = serde_json::from_str(line).unwrap_or_else(|error| {
                panic!("a line of the protocol stream is not JSON ({error}): {line}")
            });
            assert_eq!(message["jsonrpc"], "2.0", "{line}");
        }
        let notice = child.wait_with_output().await.unwrap();
        assert!(
            String::from_utf8_lossy(&notice.stderr).contains("the project is open"),
            "the notice of the readmission is on the error output: {}",
            String::from_utf8_lossy(&notice.stderr)
        );
    }

    // L-T4b: an MCP request that states a human decision lifts the store, attributed as it states.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_mcp_lift_that_states_a_human_decision_is_executed() {
        let project = BinaryProject::new();
        refuse(&project);
        let session = McpSession::start(&project, &[]).await;

        let lift = session
            .call_with_meta(
                "lift-store-layout",
                json!({}),
                json!({ "precision/attribution": { "author": "operator", "decisionOrigin": "human" } }),
            )
            .await;

        assert_eq!(lift.is_error, Some(false), "{lift:?}");
        assert_eq!(lift.structured_content.as_ref().unwrap()["ordinal"], "1");
        session.finish().await;
        let record = super::lift_record(&project, 1);
        let lifted_by = &record["lifted_by"];
        assert_eq!(lifted_by["client"], "mcp", "{lifted_by}");
        assert_eq!(lifted_by["author"], "operator", "{lifted_by}");
        assert!(
            lifted_by.get("llm").is_none(),
            "the request stated a human decision over the model default: {lifted_by}"
        );
        let status = project.run(&["status"]);
        assert!(status.status.success(), "{}", stderr(&status));
    }
}

#[test]
fn an_llm_origin_lift_is_refused_and_the_project_stays_refused() {
    let project = BinaryProject::new();
    refuse(&project);

    let output = project.run(&["--decision-origin", "llm", "lift-store-layout"]);

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("needs a human decision"),
        "{}",
        stderr(&output)
    );
    assert!(!project.run(&["status"]).status.success());
}

#[test]
fn a_project_the_binary_admits_has_no_refusal_to_lift() {
    let project = BinaryProject::new();

    let output = project.run(&["lift-store-layout"]);

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("there is no refusal to lift"),
        "{}",
        stderr(&output)
    );
    assert!(project.run(&["status"]).status.success());
}

#[test]
fn a_lift_and_a_refused_lift_are_logged_with_who_stated_the_decision() {
    let project = BinaryProject::new();
    refuse(&project);
    let attributed = |origin: &'static str| {
        [
            "--client",
            "console",
            "--author",
            "carol",
            "--decision-origin",
            origin,
            "lift-store-layout",
        ]
    };

    let denied = project.run(&attributed("llm"));
    assert!(!denied.status.success());
    let log = stderr(&denied);
    assert!(
        log.contains("store layout lift refused")
            && log.contains("console")
            && log.contains("carol"),
        "a refused lift is logged with the attribution it stated: {log}"
    );

    let lifted = project.run(&attributed("human"));
    assert!(lifted.status.success(), "{}", stderr(&lifted));
    let log = stderr(&lifted);
    assert!(
        log.contains("store layout lifted") && log.contains("console") && log.contains("carol"),
        "a lift is logged with the attribution it stated: {log}"
    );
}

// S-1 on the failure path: a project that cannot open over the lifted store leaves the daemon holding the store, so no
// other process takes it, and every project operation is told why.
#[test]
fn a_readmission_that_fails_keeps_the_store_held_and_says_why() {
    let project = BinaryProject::new();
    refuse(&project);
    std::fs::write(
        project.root().join("precision").join("project.json"),
        b"not a manifest",
    )
    .unwrap();
    let daemon = DaemonProcess::start(&project, &[]);
    json(&project.run(&["lift-store-layout"]));

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let message = loop {
        let status = project.run(&["status"]);
        assert!(!status.status.success(), "the project cannot open");
        let message = stderr(&status);
        if message.contains("cannot be opened") || std::time::Instant::now() > deadline {
            break message;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    assert!(
        message.contains("the store was lifted but the project cannot be opened"),
        "{message}"
    );
    for _ in 0..5 {
        let direct = project.run(&["--mode", "direct", "status"]);
        assert!(
            stderr(&direct).contains("another process holds the project"),
            "the failed opening released the store: {}",
            stderr(&direct)
        );
    }
    assert!(
        !message.contains("manifest"),
        "the client hears the class of the cause and no part of the cause: {message}"
    );
    let log = daemon.stop_with_stderr();
    assert!(
        log.contains("the project refused to open")
            && log.contains("the manifest is not terminated by a line feed"),
        "the process that holds the store logs the whole chain of the cause: {log}"
    );
}
