use crate::support::{BinaryProject, DaemonProcess, stderr};
use precision_api::CallFailure;
use precision_resource_bounds::ResourceBound;

#[test]
fn response_budget_zero_is_refused_before_project_or_endpoint_access() {
    for mode in ["direct", "client"] {
        let project = BinaryProject::unopened();
        assert_eq!(std::fs::read_dir(project.root()).unwrap().count(), 0);
        let output = project.run(&[
            "--mode",
            mode,
            "recompute-selected-analysis",
            "--max-response-bytes",
            "0",
        ]);
        assert!(!output.status.success());
        let expected = CallFailure::ResponseOfferZero {
            bound: ResourceBound::ApiResponseSize,
        }
        .to_string();
        assert!(stderr(&output).contains(&expected), "{}", stderr(&output));
        assert_eq!(String::from_utf8_lossy(&output.stdout), "");
        assert_eq!(std::fs::read_dir(project.root()).unwrap().count(), 0);
    }
}

fn status_bytes(project: &BinaryProject) -> String {
    project
        .succeed(&["--mode", "client", "--output", "json", "analysis-status"])
        .trim_end_matches(['\r', '\n'])
        .to_owned()
}

#[test]
fn cli_client_refuses_the_first_byte_beyond_the_exact_daemon_reply() {
    let project = BinaryProject::new();
    let _daemon = DaemonProcess::start(&project, &[]);
    let status = status_bytes(&project);
    let bytes = status.len();
    let ask = |limit: usize| {
        project.run(&[
            "--mode",
            "client",
            "--output",
            "json",
            "--api-response-size",
            &limit.to_string(),
            "analysis-status",
        ])
    };
    let accepted = ask(bytes);
    assert!(accepted.status.success(), "{}", stderr(&accepted));
    assert_eq!(
        String::from_utf8(accepted.stdout).unwrap().trim_end(),
        status
    );

    let refused = ask(bytes - 1);
    assert!(!refused.status.success());
    assert_eq!(refused.stdout.as_slice(), b"");
    let reason = stderr(&refused);
    assert!(reason.contains("operation completed"), "{reason}");
    assert!(
        reason.contains(&format!("api-response-size of {} bytes", bytes - 1)),
        "{reason}"
    );
    assert!(
        reason.contains(&format!("received {bytes} bytes")),
        "{reason}"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn mcp_client_reports_the_daemon_reply_size_and_the_completed_operation() {
    use crate::support::{McpSession, text_of, unmarked};
    use serde_json::{Value, json};

    let project = BinaryProject::new();
    let _daemon = DaemonProcess::start(&project, &[]);
    let status = status_bytes(&project);
    let bytes = status.len();
    for limit in [bytes, bytes - 1] {
        let session = McpSession::start(
            &project,
            &[
                "--mode",
                "client",
                "--api-response-size",
                &limit.to_string(),
            ],
        )
        .await;
        let answer = session.call("analysis-status", json!({})).await;
        session.finish().await;
        if limit == bytes {
            assert_eq!(answer.is_error, Some(false), "{answer:?}");
            assert_eq!(
                unmarked(answer.structured_content.unwrap()),
                serde_json::from_str::<Value>(&status).unwrap()
            );
        } else {
            assert_eq!(answer.is_error, Some(true), "{answer:?}");
            let refusal = unmarked(serde_json::from_str(&text_of(&answer)).unwrap());
            assert_eq!(refusal["code"], "resource_exhausted");
            assert_eq!(
                refusal["remedy"],
                precision_api::constants::OVER_BUDGET_REMEDY
            );
            let detail = refusal["message"].as_str().unwrap();
            assert!(
                detail.contains(&format!("api-response-size of {limit} bytes")),
                "{detail}"
            );
            assert!(
                detail.contains(&format!("received {bytes} bytes")),
                "{detail}"
            );
        }
    }
}
