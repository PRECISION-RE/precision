//! A refused cache row can be removed only by its two identities under the local lock.

use precision_binary_model::InputIdentity;
use precision_store::{Store, StoreRead, StoreWriter, TableName};
use precision_store_redb::RedbStore;

use crate::support::{BinaryProject, DaemonProcess, stderr, supplied_executable};

fn discard<'a>(publication: &'a str, content: &'a str) -> [&'a str; 5] {
    [
        "discard-report",
        "--publication",
        publication,
        "--content",
        content,
    ]
}

#[test]
fn discard_is_local_and_needs_both_identities_from_a_current_failure() {
    let project = BinaryProject::new();
    let identity = InputIdentity::of_content(b"no report").to_string();
    let args = discard(&identity, &identity);
    for partial in [&args[..1], &args[..3]] {
        assert!(!project.run(partial).status.success());
    }
    let missing = project.run(&args);
    assert!(!missing.status.success());
    assert!(stderr(&missing).contains("no report was discarded"));
    let client = project.run(&[&["--mode", "client"][..], &args].concat());
    assert!(!client.status.success());
    assert!(stderr(&client).contains("--mode direct"));
    let daemon = DaemonProcess::start(&project, &[]);
    let held = project.run(&args);
    daemon.kill();
    assert!(!held.status.success());
    assert!(
        stderr(&held).contains("exclusive access"),
        "{}",
        stderr(&held)
    );
}

fn assert_missing_report_remedy(project: &BinaryProject, input: &str) {
    let list = |mode: &str| project.run(&["--mode", mode, "list-functions", "--input", input]);
    let direct = list("direct");
    let daemon = DaemonProcess::start(project, &[]);
    let client = list("client");
    daemon.kill();
    for reply in [direct, client] {
        assert!(!reply.status.success());
        let message = stderr(&reply);
        assert_eq!(message.matches("  remedy: ").count(), 1, "{message}");
        assert!(
            message.contains("run analyze-static with the summary view"),
            "{message}"
        );
        assert!(!message.contains("discard-report"), "{message}");
    }
}

fn change_report(project: &BinaryProject) -> InputIdentity {
    let store = RedbStore::open(&project.root().join(".precision").join("state.redb")).unwrap();
    let table = TableName::new("derived-cache-results").unwrap();
    let mut writer = store.write().unwrap();
    let row = writer.last(table).unwrap().expect("a published report");
    let payload = br#"{"do-not-leak":"secret"}"#;
    writer.put(table, row.key(), payload).unwrap();
    writer.commit().unwrap();
    InputIdentity::of_content(payload)
}

#[test]
#[ignore = "requires an independently produced native workspace bundle"]
fn the_packaged_cli_refuses_changed_bytes_and_rebuilds_after_explicit_discard() {
    let executable = supplied_executable("PACKAGED_PRECISION_EXE");
    let project = BinaryProject::with_executable(&executable);
    let input = project.load_small_image();
    let analyse = [
        "--mode",
        "direct",
        "analyze-static",
        "--input",
        &input,
        "--view",
        "summary",
    ];
    let list = ["--mode", "direct", "list-functions", "--input", &input];
    project.succeed(&analyse);
    let expected = project.succeed(&list);
    let content = change_report(&project).to_string();
    let mut publication = None;
    for command in [&list[..], &analyse[..]] {
        let refused = project.run(command);
        assert!(!refused.status.success());
        let message = stderr(&refused);
        assert!(!message.contains("do-not-leak"));
        assert_eq!(message.matches("  remedy: ").count(), 1, "{message}");
        assert!(
            message.contains("discard-report --publication <report> --content <content>"),
            "{message}"
        );
        assert!(
            message.contains("analyze-static --view summary"),
            "{message}"
        );
        assert!(
            message.contains(&format!("unexpected content {content}")),
            "{message}"
        );
        let report = message
            .split_once("stored report ")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<InputIdentity>()
            .unwrap();
        assert_eq!(*publication.get_or_insert(report), report);
    }
    let publication = publication.unwrap().to_string();
    let wrong = project.run(&discard(&publication, &input));
    assert!(!wrong.status.success());
    assert!(!project.run(&list).status.success());
    let args = discard(&publication, &content);
    let reply: serde_json::Value = serde_json::from_str(&project.succeed(&args)).unwrap();
    assert_eq!(
        reply,
        serde_json::json!({"discarded":publication,"content":content})
    );
    assert!(!project.run(&args).status.success());
    assert_missing_report_remedy(&project, &input);
    project.succeed(&analyse);
    assert_eq!(project.succeed(&list), expected);
}
