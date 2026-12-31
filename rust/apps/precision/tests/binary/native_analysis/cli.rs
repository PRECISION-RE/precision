use precision_contract::precision::analysis::v1 as wire;

use super::support::{
    PRODUCED_MINIMUM_STRING_CHARACTERS, SELECTED_MINIMUM_STRING_CHARACTERS, assert_publication,
    assert_recomputed, command_arguments, invoke, parameter_arguments, revision_arguments, status,
};
use crate::support::{BinaryProject, DaemonProcess, stderr, supplied_executable};

#[test]
fn a_build_made_by_cargo_alone_publishes_native_claims_and_selects_none() {
    let project = BinaryProject::new();
    let input = project.load_image(
        "import-thunks.exe",
        &precision_fixtures::import_thunk_image(),
    );
    let before = status(&project, "direct");
    let produced: wire::ProduceNativeAnalysisResponse = invoke(
        &project,
        "direct",
        "produce-native-analysis",
        &parameter_arguments(&input, PRODUCED_MINIMUM_STRING_CHARACTERS),
    );
    assert_publication(&produced.result, &input);
    let after = status(&project, "direct");
    assert_ne!(before, after);
    assert_eq!(after.selected, []);
    assert_eq!(after.namespaces.len(), 1);
    assert_eq!(
        after.namespaces[0].namespace_id,
        produced.result.namespace_id
    );
    let empty: wire::RecomputeSelectedAnalysisResponse =
        invoke(&project, "direct", "recompute-selected-analysis", &[]);
    assert_eq!(empty.results, []);
    assert!(!empty.stop.is_set());
}

#[test]
#[ignore = "requires an independently produced native workspace bundle"]
fn production_cli_native_lifecycle_survives_restarts_and_daemon_routing() {
    let executable = supplied_executable("PACKAGED_PRECISION_EXE");
    for mode in ["direct", "client"] {
        let project = BinaryProject::with_executable(&executable);
        let input = project.load_image(
            "import-thunks.exe",
            &precision_fixtures::import_thunk_image(),
        );
        let daemon = (mode == "client").then(|| DaemonProcess::start(&project, &[]));
        lifecycle(&project, mode, &input);
        if let Some(daemon) = daemon {
            daemon.kill();
        }
    }
}

fn lifecycle(project: &BinaryProject, mode: &str, input: &str) {
    let produced: wire::ProduceNativeAnalysisResponse = invoke(
        project,
        mode,
        "produce-native-analysis",
        &parameter_arguments(input, PRODUCED_MINIMUM_STRING_CHARACTERS),
    );
    assert_publication(&produced.result, input);
    for (source, expected) in [
        ("observed", wire::NativeNamespaceSource::Observed),
        ("confirmed", wire::NativeNamespaceSource::Confirmed),
    ] {
        let summaries: wire::ListNativeNamespacesResponse = invoke(
            project,
            mode,
            "list-native-namespaces",
            &["--source".into(), source.into()],
        );
        assert_eq!(summaries.source.as_known(), Some(expected));
        let row = summaries
            .namespaces
            .iter()
            .find(|row| row.namespace_id == produced.result.namespace_id)
            .unwrap();
        assert!(matches!(
            &row.availability,
            Some(wire::native_namespace_summary::Availability::Available(_))
        ));
        let page: wire::ListNativeNamespaceClaimsResponse = invoke(
            project,
            mode,
            "list-native-namespace-claims",
            &[
                "--namespace-id".into(),
                produced.result.namespace_id.clone(),
                "--source".into(),
                source.into(),
            ],
        );
        assert_eq!(page.source.as_known(), Some(expected));
        assert_eq!(
            page.availability.as_known(),
            Some(wire::NativeSourceAvailability::Available)
        );
        assert_ne!(page.claims.len(), 0);
    }
    let before = status(project, mode);
    assert_eq!(before.selected, []);
    assert_eq!(before.namespaces.len(), 1);
    let mut selection = parameter_arguments(input, SELECTED_MINIMUM_STRING_CHARACTERS);
    selection.extend(revision_arguments(&before.revision));
    let receipt: wire::SelectNativeAnalysisResponse =
        invoke(project, mode, "select-native-analysis", &selection);
    assert!(receipt.receipt.is_set());
    let selected = status(project, mode);
    assert_eq!(selected.selected.len(), 1);
    assert_ne!(
        selected.selected[0].namespace_id,
        produced.result.namespace_id
    );
    let refused = project.run(&command_arguments(
        mode,
        "select-native-analysis",
        &selection,
    ));
    assert!(!refused.status.success());
    assert_ne!(stderr(&refused), "");
    assert_eq!(status(project, mode), selected);
    let recomputed: wire::RecomputeSelectedAnalysisResponse =
        invoke(project, mode, "recompute-selected-analysis", &[]);
    let first = assert_recomputed(&recomputed, input, &selected.selected[0].namespace_id);
    assert!(matches!(
        first.cache.outcome.as_ref(),
        Some(wire::native_report_cache_outcome::Outcome::Published(_))
    ));
    let current = status(project, mode);
    assert_eq!(current.selected, selected.selected);
    assert_eq!(current.namespaces.len(), 2);
    let idle: wire::RecomputeSelectedAnalysisResponse =
        invoke(project, mode, "recompute-selected-analysis", &[]);
    assert_eq!(idle.results, []);
    assert!(!idle.stop.is_set());
    assert_eq!(status(project, mode), current);
    let mut deselection = vec![
        "--namespace-id".into(),
        selected.selected[0].namespace_id.clone(),
    ];
    deselection.extend(revision_arguments(&current.revision));
    let receipt: wire::DeselectNativeAnalysisResponse =
        invoke(project, mode, "deselect-native-analysis", &deselection);
    assert!(receipt.receipt.is_set());
    assert_eq!(status(project, mode).selected, []);
}

#[test]
fn a_stopped_search_quantifies_gaps_without_claiming_an_entry_count() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    for view in ["summary", "full"] {
        let output = project.run(&[
            "--mode",
            "direct",
            "--log-level",
            "warn",
            "--function-search-rounds",
            "0",
            "analyze-static",
            "--input",
            &input,
            "--view",
            view,
        ]);
        let warning = stderr(&output);
        assert!(output.status.success(), "{warning}");
        assert!(
            warning.contains("file-backed executable bytes are outside recovered blocks"),
            "{warning}"
        );
        assert!(
            warning.contains("number of missing functions is unknown"),
            "{warning}"
        );
        assert!(warning.contains("--function-search-rounds"), "{warning}");
    }
}
