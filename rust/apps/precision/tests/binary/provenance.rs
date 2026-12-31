//! Executed provenance and native production cache behavior across process and serving surfaces.

use std::path::Path;

use precision_build_provenance::{BuildProvenance, ProvenanceRefusal};

use crate::support::identity;
#[cfg(feature = "mcp")]
use crate::support::{BinaryProject, stderr, supplied_builds};

#[test]
fn raw_identity_is_side_effect_free_and_copies_without_a_sidecar() {
    let directory = tempfile::tempdir().unwrap();
    let raw = Path::new(env!("CARGO_BIN_EXE_precision"));
    let expected = identity(raw, directory.path());
    assert!(matches!(
        expected.provenance,
        BuildProvenance::Unavailable(ProvenanceRefusal::AbsentInput)
    ));
    assert!(!directory.path().join("missing-project").exists());
    assert!(!directory.path().join("missing-configuration.toml").exists());
    let copied = directory.path().join(raw.file_name().unwrap());
    std::fs::copy(raw, &copied).unwrap();
    assert_eq!(identity(&copied, directory.path()), expected);
    assert_eq!(identity(&copied, directory.path()), expected);
}

#[cfg(feature = "mcp")]
fn analyze(project: &BinaryProject, executable: &Path, input: &str, expected: &str) -> Vec<u8> {
    let output = project
        .command_with_executable(
            executable,
            &[
                "--mode",
                "direct",
                "--log-level",
                "debug",
                "--output",
                "json",
                "analyze-static",
                "--input",
                input,
            ],
        )
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).contains(expected), "{}", stderr(&output));
    output.stdout
}

#[cfg(feature = "mcp")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires two independently produced native workspace bundles"]
async fn production_copy_restart_and_server_identity_control_cache_reuse() {
    use crate::support::{DaemonProcess, McpSession, text_of};
    use serde_json::json;

    let directory = tempfile::tempdir().unwrap();
    let [(first, first_identity), (alternate, alternate_identity)] =
        supplied_builds(directory.path());
    let copied = directory.path().join(first.file_name().unwrap());
    std::fs::copy(&first, &copied).unwrap();
    assert_eq!(identity(&copied, directory.path()), first_identity);
    assert_eq!(identity(&copied, directory.path()), first_identity);
    let project = BinaryProject::with_executable(&copied);
    eprintln!(
        "disposable production qualification project: {}",
        project.root().display()
    );
    eprintln!("copied executable without sidecar: {}", copied.display());
    eprintln!("executing identity: {first_identity:?}");
    eprintln!("alternate executing identity: {alternate_identity:?}");
    let input = project.load_small_image();
    let fresh = analyze(&project, &copied, &input, "outcome=Stored");
    assert_eq!(
        analyze(&project, &copied, &input, "cache hit accepted"),
        fresh
    );
    assert_eq!(
        analyze(&project, &alternate, &input, "outcome=Stored"),
        fresh
    );
    assert_eq!(
        analyze(&project, &alternate, &input, "cache hit accepted"),
        fresh
    );
    // A build without marker has the digest of its executable: its own report, never one of a package.
    let raw = Path::new(env!("CARGO_BIN_EXE_precision"));
    assert_eq!(analyze(&project, raw, &input, "outcome=Stored"), fresh);
    assert_eq!(analyze(&project, raw, &input, "cache hit accepted"), fresh);
    assert_eq!(
        analyze(&project, &copied, &input, "cache hit accepted"),
        fresh
    );

    let direct_mcp = McpSession::start(&project, &[]).await;
    let by_tool = direct_mcp
        .call("analyze-static", json!({"input":input}))
        .await;
    direct_mcp.finish().await;
    assert_eq!(by_tool.is_error, Some(false));
    assert_eq!(text_of(&by_tool).as_bytes(), fresh.trim_ascii_end());

    let daemon = DaemonProcess::start(&project, &["--log-level", "debug"]);
    let client = project
        .command_with_executable(
            &alternate,
            &[
                "--mode",
                "client",
                "--output",
                "json",
                "analyze-static",
                "--input",
                &input,
            ],
        )
        .output()
        .unwrap();
    assert!(client.status.success(), "{}", stderr(&client));
    assert_eq!(client.stdout, fresh);
    let remote_mcp = McpSession::start(&project, &["--mode", "client"]).await;
    let remote_tool = remote_mcp
        .call("analyze-static", json!({"input":input}))
        .await;
    remote_mcp.finish().await;
    assert_eq!(remote_tool.is_error, Some(false));
    assert_eq!(text_of(&remote_tool).as_bytes(), fresh.trim_ascii_end());
    let diagnostics = daemon.stop_with_stderr();
    assert!(diagnostics.contains("cache hit accepted"), "{diagnostics}");
    assert!(
        diagnostics.contains(&format!("{first_identity:?}")),
        "{diagnostics}"
    );
    assert!(
        !diagnostics.contains(&format!("{alternate_identity:?}")),
        "{diagnostics}"
    );
}
