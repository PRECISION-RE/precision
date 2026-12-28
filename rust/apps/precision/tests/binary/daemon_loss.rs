//! The daemon vanishes under a client that lives on: what the client reaches next, and what its reader is told.

use crate::support::{BinaryProject, DaemonProcess, stderr};

#[test]
fn a_command_given_after_the_daemon_was_restarted_reaches_the_new_one() {
    let project = BinaryProject::new();
    DaemonProcess::start(&project, &[]).kill();
    let daemon = DaemonProcess::start(&project, &[]);

    let status = project.run(&["--mode", "client", "status"]);

    daemon.kill();
    assert!(status.status.success(), "{}", stderr(&status));
}

/// Pause the reader of a real CLI listing inside its first page. The remaining requests have
/// to discover the new endpoint on the same client, without losing or repeating any page.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_keeps_walking_its_pages_across_a_daemon_restart() {
    use std::process::Stdio;
    use std::time::Duration;

    use precision_fixtures::small_image_with_code;
    use tokio::io::AsyncReadExt;
    use tokio::time::timeout;

    const LIMIT: Duration = Duration::from_secs(120);
    const INSTRUCTIONS_PER_PAGE: usize = 4096;
    const PAGES: usize = 4;
    const NOP: u8 = 0x90;
    const MIN_FIRST_PAGE_BYTES: usize = 128 * 1024;

    let project = BinaryProject::new();
    // Both daemons and the direct reader must allow the requested page to fill the pipe.
    project.write_configuration(&format!("page-entries = {INSTRUCTIONS_PER_PAGE}\n"));
    let image = small_image_with_code(&vec![NOP; PAGES * INSTRUCTIONS_PER_PAGE]);
    let input = project.load_image("listing.exe", &image);
    let size = INSTRUCTIONS_PER_PAGE.to_string();
    let command = [
        "--output",
        "json",
        "disassemble-linear",
        "--input",
        &input,
        "--section",
        ".text",
        "--page-size",
        &size,
    ];
    let expected = project.succeed_within(&command, LIMIT);
    assert!(expected.lines().count() >= PAGES);
    let first_page = expected.lines().next().unwrap();
    assert!(
        first_page.len() > MIN_FIRST_PAGE_BYTES,
        "first page has {} bytes",
        first_page.len()
    );
    let first = DaemonProcess::start(&project, &[]);
    let mut args = vec!["--mode", "client"];
    args.extend_from_slice(&command);
    let mut listing = tokio::process::Command::from(project.command(&args))
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut prefix = [0_u8; 1];
    let pipe = listing.stdout.as_mut().unwrap();
    timeout(LIMIT, pipe.read_exact(&mut prefix))
        .await
        .unwrap()
        .unwrap();
    first.kill();
    let second = DaemonProcess::start(&project, &[]);
    assert!(listing.try_wait().unwrap().is_none());
    let output = timeout(LIMIT, listing.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    second.kill();
    assert!(output.status.success(), "{}", stderr(&output));
    let mut bytes = prefix.to_vec();
    bytes.extend(output.stdout);
    assert_eq!(bytes.len(), expected.len());
    assert!(
        bytes == expected.as_bytes(),
        "the restarted listing differs from the direct listing"
    );
}

#[cfg(feature = "mcp")]
mod mcp_session {
    use serde_json::json;

    use crate::support::{BinaryProject, DaemonProcess, McpSession, text_of};

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_reaches_the_daemon_started_after_its_own_was_killed() {
        let project = BinaryProject::new();
        let first = DaemonProcess::start(&project, &[]);
        let session = McpSession::start(&project, &[]).await;
        let before = session.call("status", json!({})).await;
        assert_eq!(before.is_error, Some(false), "{before:?}");
        first.kill();
        let second = DaemonProcess::start(&project, &[]);

        let after = session.call("status", json!({})).await;

        session.finish().await;
        second.kill();
        assert_eq!(after.is_error, Some(false), "{after:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_whose_daemon_is_gone_is_told_that_the_request_was_not_sent() {
        let project = BinaryProject::new();
        let daemon = DaemonProcess::start(&project, &[]);
        let session = McpSession::start(&project, &[]).await;
        let before = session.call("status", json!({})).await;
        assert_eq!(before.is_error, Some(false), "{before:?}");
        daemon.kill();

        let after = session.call("status", json!({})).await;

        session.finish().await;
        assert_eq!(after.is_error, Some(true), "{after:?}");
        let told = text_of(&after);
        assert!(told.contains("the request was not sent"), "{told}");
        // The code stands in its member, not again in the message.
        assert_eq!(told.matches("unavailable").count(), 1, "{told}");
    }
}

/// A change the daemon records and then dies before it answers.
#[cfg(feature = "fault-injection")]
mod cut_answer {
    use precision_project::CUT_POINT_NAMES;
    use serde_json::Value;

    use crate::support::{BinaryProject, DaemonProcess, stderr, text_address};

    /// The daemon dies once the change is in its journal.
    const AFTER_THE_JOURNAL: &str = "journal-committed-before-materialization";

    /// The text of the change whose answer is cut.
    const COMMENT: &str = "a comment whose answer is cut";

    /// A daemon on `project` that dies on its first change, after the journal holds it.
    fn dying_daemon(project: &BinaryProject) -> DaemonProcess {
        assert!(CUT_POINT_NAMES.contains(&AFTER_THE_JOURNAL));
        DaemonProcess::start(project, &["--fault-injection-cut-point", AFTER_THE_JOURNAL])
    }

    fn journal_sequence(project: &BinaryProject) -> u64 {
        let status: Value =
            serde_json::from_str(&project.succeed(&["--output", "json", "status"])).unwrap();
        status["journalSequence"]
            .as_str()
            .map_or(0, |sequence| sequence.parse().unwrap())
    }

    /// The journal gained one entry and the comment reads once.
    fn assert_held_once(project: &BinaryProject, input: &str, before: u64) {
        assert_eq!(journal_sequence(project), before + 1);
        let address = text_address();
        let annotations = project.succeed(&[
            "--output",
            "json",
            "annotations",
            "--element-input",
            input,
            "--element-stage",
            "runtime-image",
            "--element-address",
            &address,
        ]);
        assert_eq!(annotations.matches(COMMENT).count(), 1, "{annotations}");
    }

    #[test]
    fn the_command_line_says_that_the_change_may_have_been_made() {
        let project = BinaryProject::new();
        let input = project.load_small_image();
        let before = journal_sequence(&project);
        let mut daemon = dying_daemon(&project);
        let address = text_address();

        let output = project.run(&[
            "--mode",
            "client",
            "comment-address",
            "--element-input",
            &input,
            "--element-stage",
            "runtime-image",
            "--element-address",
            &address,
            "--text",
            COMMENT,
        ]);

        assert!(!output.status.success());
        let told = stderr(&output);
        assert!(
            told.contains("the request was sent and its answer was lost"),
            "{told}"
        );
        assert!(told.contains("may have been made"), "{told}");
        // The code of the failure is written once.
        assert_eq!(told.matches("unknown").count(), 1, "{told}");
        assert!(!told.contains("unavailable"), "{told}");
        assert!(daemon.ended_by_itself());
        assert_held_once(&project, &input, before);
    }

    #[cfg(feature = "mcp")]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_tool_call_says_that_the_change_may_have_been_made() {
        use serde_json::json;

        use crate::support::{McpSession, element, text_of};

        let project = BinaryProject::new();
        let input = project.load_small_image();
        let before = journal_sequence(&project);
        let mut daemon = dying_daemon(&project);
        let session = McpSession::start(&project, &["--author", "alice", "--model", "m"]).await;

        let result = session
            .call(
                "comment-address",
                json!({ "element": element(&input), "text": COMMENT }),
            )
            .await;

        session.finish().await;
        assert_eq!(result.is_error, Some(true), "{result:?}");
        let told: Value = serde_json::from_str(&text_of(&result)).unwrap();
        assert_eq!(told["code"], "unknown", "{told}");
        let message = told["message"]["mixedText"].as_str().unwrap();
        assert!(message.contains("may have been made"), "{message}");
        // The code stands in its member, not again in the message.
        assert!(!message.contains("unknown"), "{message}");
        assert!(daemon.ended_by_itself());
        assert_held_once(&project, &input, before);
    }
}
