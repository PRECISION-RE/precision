//! Generated Windows images and compiler export checks.

use crate::support::{BinaryProject, number, supplied_executable};
use precision_fixtures::GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const PE32_PLUS_MAGIC: u64 = 0x20b;
const PE32_PLUS_REFUSAL: &str = "the image is a 64-bit portable executable";

#[test]
#[ignore = "requires a native bundle and generated Windows fixtures"]
fn generated_images_match_declared_entries_and_loader_diagnostics() {
    let generated =
        PathBuf::from(std::env::var_os(GENERATED_WINDOWS_CORPUS_ROOT_VARIABLE).unwrap());
    let evidence = PathBuf::from(std::env::var_os("REFERENCE_WINDOWS_EVIDENCE_ROOT").unwrap());
    std::fs::create_dir_all(&evidence).unwrap();
    let executable = supplied_executable("PACKAGED_PRECISION_EXE");
    let artifacts: Value = serde_json::from_slice(
        &std::fs::read(generated.join("evidence/cpp-fixture-artifacts.json")).unwrap(),
    )
    .unwrap();
    let inputs = artifacts["artifacts"].as_array().unwrap();
    assert!(!inputs.is_empty(), "the compiler fixture manifest is empty");
    let mut failures = Vec::new();
    for (index, reference) in inputs.iter().enumerate() {
        let path = generated.join(reference["path"].as_str().unwrap());
        assert_input_identity(&path, reference);
        let project = BinaryProject::with_executable(&executable);
        let findings = examine(&project, &path, &evidence, index, reference);
        assert_input_identity(&path, reference);
        println!("{findings}");
        if findings["oracle_satisfied"] != true {
            failures.push(reference["path"].clone());
        }
    }
    assert_eq!(failures, Vec::<Value>::new());
}

fn examine(
    project: &BinaryProject,
    path: &Path,
    evidence: &Path,
    index: usize,
    reference: &Value,
) -> Value {
    let relative = reference["path"].as_str().unwrap();
    assert_input_identity(path, reference);
    let identity = reference["sha256"].as_str().unwrap();
    let loaded = project.run(&["load", "--path", &path.to_string_lossy()]);
    retain_output(evidence, index, "load", &loaded);
    if reference["optional_header_magic"].as_u64() == Some(PE32_PLUS_MAGIC) {
        let refused = !loaded.status.success()
            && String::from_utf8_lossy(&loaded.stderr).contains(PE32_PLUS_REFUSAL);
        return json!({
            "path": relative,
            "oracle_satisfied": refused,
            "stage": "load",
            "oracle_scope": "Existing PE32+ loader refusal"
        });
    }
    if !loaded.status.success() {
        let overlap = &reference["header_and_section_file_overlap"];
        let diagnostic = String::from_utf8_lossy(&loaded.stderr);
        let documented_overlap = match (
            overlap["header_bytes"].as_u64(),
            overlap["section_start"].as_u64(),
            overlap["section_bytes"].as_u64(),
        ) {
            (Some(headers), Some(section_start), Some(section_bytes)) => {
                let ranges = format!(
                    "AddressRange {{ start: FileOffset(0), length: {headers} }} and \
                     AddressRange {{ start: FileOffset({section_start}), length: {section_bytes} }}",
                );
                diagnostic.contains("segments overlap in the file image")
                    && diagnostic.contains(ranges.as_str())
            }
            _ => false,
        };
        return json!({
            "path": relative,
            "oracle_satisfied": documented_overlap,
            "stage": "load",
            "oracle_scope": if overlap.is_object() {
                "Packed PE with documented header and section file overlap"
            } else {
                "Native PE load"
            }
        });
    }
    let loaded: Value = serde_json::from_slice(&loaded.stdout).unwrap();
    if loaded["input"] != identity
        || number(&loaded["entryPoint"])
            != number(&loaded["imageBase"]) + reference["entry_rva"].as_u64().unwrap()
    {
        return json!({"path":relative,"oracle_satisfied":false,"stage":"load","failure":"input identity or entry address"});
    }
    let analysis = project.run(&["analyze-static", "--input", identity]);
    retain_output(evidence, index, "analysis", &analysis);
    if !analysis.status.success() {
        return json!({"path":relative,"oracle_satisfied":false,"stage":"analysis"});
    }
    inspect(
        reference,
        &loaded,
        &serde_json::from_slice(&analysis.stdout).unwrap(),
    )
}

fn assert_input_identity(path: &Path, reference: &Value) {
    let bytes = std::fs::read(path).unwrap();
    let identity = precision_binary_model::InputIdentity::of_content(&bytes).to_string();
    assert_eq!(identity, reference["sha256"].as_str().unwrap());
    assert_eq!(bytes.len() as u64, reference["bytes"].as_u64().unwrap());
}

fn inspect(reference: &Value, loaded: &Value, report: &Value) -> Value {
    let functions = report["functions"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let entries: BTreeSet<_> = functions
        .iter()
        .map(|function| number(&function["entry"]))
        .collect();
    let mut expected = BTreeSet::from([number(&loaded["entryPoint"])]);
    if let Some(exports) = reference["exports"].as_array() {
        expected.extend(
            exports
                .iter()
                .map(|export| number(&loaded["imageBase"]) + export["rva"].as_u64().unwrap()),
        );
    }
    let missing: Vec<_> = expected.difference(&entries).copied().collect();
    let graph = &report["callGraph"];
    let graph_entries = graph["functions"]
        .as_array()
        .map(|entries| entries.iter().map(number).collect::<BTreeSet<_>>());
    let graph_consistent = graph_entries.as_ref() == Some(&entries);
    let scope = if reference["kind"] == "managed_clr" {
        "Native PE entry stub of a CLR container"
    } else {
        "Native PE entry and declared export addresses"
    };
    json!({
        "path": reference["path"],
        "oracle_satisfied": missing.is_empty() && graph_consistent,
        "oracle_scope": scope,
        "missing_entries": missing,
        "call_graph_node_set_consistent": graph_consistent,
        "functions": functions.len(),
        "call_edges": graph["edges"].as_array().map_or(0, Vec::len),
        "diagnostics": report["diagnostics"].as_array().map_or(0, Vec::len)
    })
}

fn retain_output(root: &Path, index: usize, stage: &str, output: &std::process::Output) {
    std::fs::write(
        root.join(format!("{index}-{stage}-stdout.json")),
        &output.stdout,
    )
    .unwrap();
    std::fs::write(
        root.join(format!("{index}-{stage}-stderr.txt")),
        &output.stderr,
    )
    .unwrap();
    std::fs::write(
        root.join(format!("{index}-{stage}-exit.txt")),
        output.status.to_string(),
    )
    .unwrap();
}
