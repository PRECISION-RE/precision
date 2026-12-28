//! Operational notices belong on stderr, keeping the receipt machine-readable.

use crate::support::{BinaryProject, DaemonProcess, stderr};

#[test]
fn the_cli_preserves_the_receipt_and_reports_an_unranked_reference_in_both_modes() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let source = precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS;
    let mut previous = None;
    for mode in ["direct", "client"] {
        let daemon = (mode == "client").then(|| DaemonProcess::start(&project, &[]));
        let result = project.run(&[
            "--mode",
            mode,
            "--output",
            "json",
            "--decision-origin",
            "llm",
            "--client",
            "agent",
            "--model",
            "model-test",
            "--author",
            "bob",
            "decide-fact",
            "--subject-address-input",
            &input,
            "--subject-address-stage",
            "runtime-image",
            "--subject-address-address",
            &source.to_string(),
            "--value-cross-reference-kind",
            "data",
            "--value-cross-reference-target-stage",
            "runtime-image",
            "--value-cross-reference-target-address",
            &(source + 1).to_string(),
            "--value-cross-reference-membership",
            "included",
        ]);
        if let Some(daemon) = daemon {
            daemon.kill();
        }
        let message = stderr(&result);
        assert!(result.status.success(), "{mode}: {message}");
        assert!(
            message.contains("without effect") && message.contains("no rank"),
            "{mode}: {message}"
        );
        let record: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
        assert!(record["receipt"]["claimId"].is_string());
        assert_eq!(previous.get_or_insert_with(|| record.clone()), &record);
    }
}
