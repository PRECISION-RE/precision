//! The MCP server run as a process, driven over its standard input and output by a client.

use std::process::Stdio;

use serde_json::{Value, json};

use crate::support::{
    BinaryProject, DaemonProcess, McpSession, element, text_address, text_of, tool_pages, unmarked,
};

#[tokio::test(flavor = "multi_thread")]
async fn stdio_admission_keeps_refusals_visible_and_protocol_and_good_facts_usable() {
    let project = BinaryProject::new();
    let input = crate::opening_fixtures::prepare_opening_refusals(&project);
    let session = McpSession::start(&project, &[]).await;
    for (address, expected) in [
        ("4198400", "retained_entry"),
        ("4198401", "imported_sibling"),
    ] {
        let annotations = session.call("annotations", json!({
            "element": { "input": input, "stage": "IMAGE_STAGE_RUNTIME_IMAGE", "address": address }
        })).await;
        assert_eq!(annotations.is_error, Some(false), "{annotations:?}");
        let answered = unmarked(annotations.structured_content.unwrap());
        assert_eq!(answered["primary"]["name"], expected);
    }
    let diagnostics = session.finish_with_diagnostics().await;
    crate::opening_fixtures::assert_opening_refusal(&diagnostics);
    crate::opening_fixtures::assert_admitted_facts(&project, &input);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_lists_a_tool_for_every_operation_the_command_line_has() {
    let project = BinaryProject::new();
    let session = McpSession::start(&project, &[]).await;

    let tools = session.client.list_all_tools().await.unwrap();
    session.finish().await;

    let help = project.succeed(&["--help"]);
    for tool in &tools {
        assert!(
            help.contains(&format!("  {} ", tool.name)),
            "the command line has no command {}",
            tool.name
        );
    }
    let required = precision_fixtures::OPERATION_REQUIREMENTS;
    assert_eq!(tools.len(), required.len());
    let names = tools
        .iter()
        .map(|tool| tool.name.as_ref())
        .collect::<std::collections::BTreeSet<_>>();
    let required_names = required
        .iter()
        .map(|operation| operation.cli_name)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(names, required_names);
}

#[tokio::test(flavor = "multi_thread")]
async fn owned_claim_retraction_has_identical_receipts_through_cli_daemon_and_mcp() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let identity = [
        "--client",
        "mcp",
        "--author",
        "alice",
        "--model",
        "exact-model",
        "--decision-origin",
        "llm",
    ];
    let address = text_address();
    let mut rename = identity.to_vec();
    rename.extend([
        "--output",
        "json",
        "rename-function",
        "--element-input",
        &input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &address,
        "--new-name",
        "named",
    ]);
    let renamed: Value = serde_json::from_str(&project.succeed(&rename)).unwrap();
    let claim = renamed["receipt"]["claimId"].as_str().unwrap();
    let mut retract = identity.to_vec();
    retract.extend([
        "--output",
        "json",
        "retract-claim",
        "--subject-address-input",
        &input,
        "--subject-address-stage",
        "runtime-image",
        "--subject-address-address",
        &address,
        "--claim-id",
        claim,
    ]);
    let direct = project.succeed(&retract);
    assert_eq!(project.succeed(&retract), direct);
    let daemon = DaemonProcess::start(&project, &[]);
    let mut served = vec!["--mode", "client"];
    served.extend_from_slice(&retract);
    assert_eq!(project.succeed(&served), direct);
    daemon.kill();
    let session = McpSession::start(&project, &identity).await;
    let arguments = json!({ "subject": { "address": element(&input) }, "claimId": claim });
    let through_tool = session.call("retract-claim", arguments.clone()).await;
    assert_eq!(through_tool.is_error, Some(false), "{through_tool:?}");
    let repeated = session.call("retract-claim", arguments).await;
    assert_eq!(through_tool.structured_content, repeated.structured_content);
    assert_eq!(
        through_tool.structured_content,
        Some(serde_json::from_str(&direct).unwrap())
    );
    session.finish().await;
    let files = project.entity_files();
    assert_eq!(files.len(), 1);
    let text = std::fs::read_to_string(&files[0]).unwrap();
    let retained: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(retained["id"], claim);
    assert_eq!(retained["status"], "retracted");
}

#[tokio::test(flavor = "multi_thread")]
async fn claim_and_fact_queries_preserve_provenance_and_support_through_cli_daemon_and_mcp() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let session =
        McpSession::start(&project, &["--author", "alice", "--model", "exact-model"]).await;
    let renamed = session
        .call(
            "rename-function",
            json!({"element":element(&input),"newName":"kept"}),
        )
        .await;
    assert_eq!(renamed.is_error, Some(false));
    session.finish().await;
    let address = text_address();
    for operation in ["get-claims", "get-facts"] {
        let command = [
            "--output",
            "json",
            operation,
            "--subject-address-input",
            &input,
            "--subject-address-stage",
            "runtime-image",
            "--subject-address-address",
            &address,
        ];
        let direct = project.succeed(&command);
        let expected: Value = serde_json::from_str(&direct).unwrap();
        if operation == "get-claims" {
            let claims = expected["claims"].as_array().unwrap();
            assert_eq!(claims.len(), 1);
            assert_eq!(claims[0]["value"]["name"]["name"], "kept");
            assert_eq!(claims[0]["attribution"]["complete"]["author"], "alice");
            assert_eq!(
                claims[0]["attribution"]["complete"]["llm"]["model"],
                "exact-model"
            );
            assert_eq!(claims[0]["status"], "CLAIM_STATUS_ACTIVE");
        } else {
            let facts = expected["facts"].as_array().unwrap();
            assert_eq!(facts.len(), 1);
            assert_eq!(facts[0]["names"]["primary"]["name"], "kept");
            assert_eq!(
                facts[0]["names"]["primary"]["claims"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
            assert_eq!(
                facts[0]["standings"][0]["standing"],
                "CLAIM_STANDING_EFFECTIVE"
            );
        }
        let arguments = json!({"subject":{"address":element(&input)}});
        let session = McpSession::start(&project, &[]).await;
        let by_tool = session.call(operation, arguments.clone()).await;
        assert_eq!(by_tool.is_error, Some(false));
        assert_eq!(
            by_tool.structured_content.map(unmarked),
            Some(expected.clone())
        );
        session.finish().await;
        let daemon = DaemonProcess::start(&project, &[]);
        let mut served = vec!["--mode", "client"];
        served.extend_from_slice(&command);
        assert_eq!(project.succeed(&served), direct);
        let session = McpSession::start(&project, &[]).await;
        let served_tool = session.call(operation, arguments).await;
        assert_eq!(served_tool.is_error, Some(false));
        assert_eq!(served_tool.structured_content.map(unmarked), Some(expected));
        session.finish().await;
        daemon.kill();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_linear_disassembly_is_the_same_bytes_from_the_command_line_the_daemon_and_the_tool() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    // Pages of a hundred instructions cut the section of the small image into several.
    let command = [
        "--output",
        "json",
        "disassemble-linear",
        "--input",
        &input,
        "--section",
        ".text",
        "--page-size",
        "100",
    ];
    let direct = project.succeed(&command);
    let arguments = json!({ "input": input, "section": ".text", "pageSize": 100 });

    let session = McpSession::start(&project, &[]).await;
    let by_tool = tool_pages(&session, "disassemble-linear", &arguments).await;
    session.finish().await;

    let daemon = DaemonProcess::start(&project, &[]);
    let mut as_client = vec!["--mode", "client"];
    as_client.extend_from_slice(&command);
    let through_daemon = project.succeed(&as_client);
    let session = McpSession::start(&project, &[]).await;
    let tool_through_daemon = tool_pages(&session, "disassemble-linear", &arguments).await;
    session.finish().await;
    daemon.kill();

    // The command line writes one page on each line.
    let expected: Vec<&str> = direct.lines().collect();
    assert!(expected.len() > 1, "{direct}");
    assert_eq!(by_tool, expected);
    assert_eq!(through_daemon, direct);
    assert_eq!(tool_through_daemon, expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rename_and_a_comment_through_the_tools_are_attributed_claim_lines_that_undo_retracts() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let session =
        McpSession::start(&project, &["--author", "alice", "--model", "model-test"]).await;

    let renamed = session
        .call(
            "rename-function",
            json!({ "element": element(&input), "newName": "entry_main" }),
        )
        .await;
    let commented = session
        .call(
            "comment-address",
            json!({ "element": element(&input), "text": "prologue of the entry" }),
        )
        .await;
    assert_eq!(renamed.is_error, Some(false), "{renamed:?}");
    assert_eq!(commented.is_error, Some(false), "{commented:?}");
    let files = project.entity_files();
    assert_eq!(files.len(), 1, "{files:?}");
    let text = std::fs::read_to_string(&files[0]).unwrap();
    for needle in [
        "\"client\":\"mcp\"",
        "\"author\":\"alice\"",
        "\"model\":\"model-test\"",
        "\"source\":\"llm_decision\"",
        "\"name\":\"entry_main\"",
        "\"text\":\"prologue of the entry\"",
    ] {
        assert!(text.contains(needle), "{needle} is missing from {text}");
    }

    for result in [&commented, &renamed] {
        let sequence = result.structured_content.as_ref().unwrap()["receipt"]["sequence"]
            .as_str()
            .unwrap()
            .to_owned();
        let undone = session.call("undo", json!({ "sequence": sequence })).await;
        assert_eq!(undone.is_error, Some(false), "{undone:?}");
    }
    session.finish().await;

    assert_eq!(project.entity_files().len(), 0);
    let annotations = project.succeed(&[
        "annotations",
        "--element-input",
        &input,
        "--element-stage",
        "runtime-image",
        "--element-address",
        &text_address(),
    ]);
    assert!(!annotations.contains("entry_main"), "{annotations}");
}

#[tokio::test(flavor = "multi_thread")]
async fn recursive_graphs_are_identical_through_direct_daemon_and_mcp_surfaces() {
    let parsed = static_surface_parity(&precision_fixtures::import_thunk_image()).await;
    assert_eq!(parsed["functions"].as_array().unwrap().len(), 3);
    assert_eq!(
        parsed["functions"][1]["thunk"]["jumpAddresses"],
        json!(["4198416", "4198424"])
    );
    assert_eq!(parsed["functions"][1]["thunk"]["address"], "4198736");
    assert_eq!(
        parsed["functions"][1]["thunk"]["kind"],
        "TRANSFER_DESTINATION_KIND_IMPORT_SLOT"
    );
    assert_eq!(parsed["functions"][2]["entry"], "4198424");
    assert_eq!(
        parsed["functions"][2]["evidence"][0]["origin"],
        "STATIC_SEED_ORIGIN_IMPORT_THUNK"
    );
    assert_eq!(parsed["decoder"], "iced-x86");
}

#[tokio::test(flavor = "multi_thread")]
async fn indexed_dispatch_is_identical_through_direct_daemon_and_mcp_surfaces() {
    let parsed = static_surface_parity(&precision_fixtures::switch_image()).await;
    assert_eq!(parsed["jumpTables"][0]["dispatch"], "4198405");
    assert_eq!(
        parsed["jumpTables"][0]["entries"].as_array().unwrap().len(),
        3
    );
}

async fn static_surface_parity(bytes: &[u8]) -> serde_json::Value {
    let project = BinaryProject::new();
    let inputs = tempfile::tempdir().unwrap();
    let path = inputs.path().join("static-analysis.exe");
    std::fs::write(&path, bytes).unwrap();
    project.succeed(&["load", "--path", &path.to_string_lossy()]);
    let input = precision_binary_model::InputIdentity::of_content(bytes).to_string();
    static_project_surface_parity(&project, &input).await
}

async fn static_project_surface_parity(project: &BinaryProject, input: &str) -> serde_json::Value {
    let command = ["--output", "json", "analyze-static", "--input", input];
    let direct = project.succeed(&command);
    let parsed: serde_json::Value = serde_json::from_str(&direct).unwrap();
    let session = McpSession::start(project, &[]).await;
    let by_tool = session
        .call("analyze-static", json!({"input": input}))
        .await;
    session.finish().await;
    let daemon = DaemonProcess::start(project, &[]);
    let mut as_client = vec!["--mode", "client"];
    as_client.extend_from_slice(&command);
    let through_daemon = project.succeed(&as_client);
    let session = McpSession::start(project, &[]).await;
    let tool_through_daemon = session
        .call("analyze-static", json!({"input": input}))
        .await;
    session.finish().await;
    daemon.kill();
    let expected = direct.trim_end_matches('\n');
    assert_eq!(by_tool.is_error, Some(false));
    assert_eq!(tool_through_daemon.is_error, Some(false));
    // The tool answers what the command line answers, each text the product did not write inside its mark.
    let answered = serde_json::from_str(&text_of(&by_tool)).unwrap();
    assert_eq!(unmarked(answered), parsed);
    assert_eq!(through_daemon.trim_end_matches('\n'), expected);
    assert_eq!(text_of(&tool_through_daemon), text_of(&by_tool));
    parsed
}

#[tokio::test(flavor = "multi_thread")]
async fn effective_no_return_and_restored_flow_agree_through_every_surface() {
    let project = BinaryProject::new();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("return-flow.exe");
    let bytes = precision_fixtures::import_thunk_image();
    std::fs::write(&path, &bytes).unwrap();
    project.succeed(&["load", "--path", &path.to_string_lossy()]);
    let input = precision_binary_model::InputIdentity::of_content(&bytes).to_string();
    let baseline = static_project_surface_parity(&project, &input).await;
    let has_continuation = |report: &Value| {
        report["references"].as_array().unwrap().iter().any(|edge| {
            edge["source"] == "4198400"
                && edge["target"] == "4198405"
                && edge["kind"] == "FLOW_EDGE_KIND_FALLTHROUGH"
        })
    };
    assert!(has_continuation(&baseline));
    let receipt = project.succeed(&[
        "--author",
        "alice",
        "--decision-origin",
        "human",
        "--output",
        "json",
        "decide-fact",
        "--subject-address-input",
        &input,
        "--subject-address-stage",
        "file-image",
        "--subject-address-address",
        "0x210",
        "--value-no-return",
        "does-not-return",
    ]);
    let receipt: Value = serde_json::from_str(&receipt).unwrap();
    let originals: Vec<_> = project
        .entity_files()
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect();
    let stopped = static_project_surface_parity(&project, &input).await;
    assert!(!has_continuation(&stopped));
    assert_eq!(stopped["functions"].as_array().unwrap().len(), 3);
    assert_eq!(
        stopped["functions"][1]["thunk"],
        baseline["functions"][1]["thunk"]
    );
    assert_eq!(stopped["functions"][2], baseline["functions"][2]);
    for (path, bytes) in originals {
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
    project.succeed(&[
        "undo",
        "--sequence",
        receipt["receipt"]["sequence"].as_str().unwrap(),
    ]);
    assert_eq!(
        static_project_surface_parity(&project, &input).await,
        baseline
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn each_tracking_level_changes_what_the_tool_call_records() {
    let mut recorded = Vec::new();
    for level in ["complete", "reduced", "minimal"] {
        let project = BinaryProject::new();
        let input = project.load_small_image();
        let session = McpSession::start(
            &project,
            &[
                "--tracking-level",
                level,
                "--author",
                "alice",
                "--model",
                "model-test",
            ],
        )
        .await;
        let result = session
            .call(
                "comment-address",
                json!({ "element": element(&input), "text": level }),
            )
            .await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
        session.finish().await;
        let files = project.entity_files();
        let line = std::fs::read_to_string(&files[0]).unwrap();
        let claim: Value = serde_json::from_str(line.lines().next().unwrap()).unwrap();
        recorded.push((level, claim["content"]["attribution"].clone()));
    }

    let [complete, reduced, minimal] = [&recorded[0].1, &recorded[1].1, &recorded[2].1];
    assert_eq!(complete["author"], "alice", "{complete}");
    assert_eq!(complete["llm"]["model"], "model-test", "{complete}");
    assert!(reduced["author"].is_null(), "{reduced}");
    assert!(reduced["llm"]["model"].is_null(), "{reduced}");
    assert_eq!(reduced["client"], "mcp", "{reduced}");
    assert!(minimal["author"].is_null(), "{minimal}");
    assert_eq!(minimal["client"], "mcp", "{minimal}");
    assert_ne!(reduced, minimal, "reduced keeps more than minimal");
}

#[tokio::test(flavor = "multi_thread")]
async fn rtti_is_identical_through_direct_daemon_and_mcp_surfaces() {
    let parsed = static_surface_parity(&precision_fixtures::msvc_rtti_image()).await;
    assert_eq!(parsed["functions"].as_array().unwrap().len(), 3);
    assert_eq!(parsed["classes"][0]["decoratedName"], ".?AVDerived@@");
    assert_eq!(parsed["classes"][0]["bases"].as_array().unwrap().len(), 3);
    assert_eq!(parsed["virtualTables"].as_array().unwrap().len(), 2);
    assert_eq!(parsed["virtualTables"][1]["rtti"]["objectOffset"], 8);
}

/// Entry of every function of a report, as its JSON writes it.
fn entries(report: &Value) -> Vec<&str> {
    report["functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|function| function["entry"].as_str().unwrap())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn object_tables_are_identical_through_direct_daemon_and_mcp_surfaces() {
    let parsed = static_surface_parity(&precision_fixtures::msvc_object_tables_image()).await;
    // The entry, three methods and the store at 0x00401050, which stands between filler as a function does.
    assert_eq!(
        entries(&parsed),
        ["4198400", "4198432", "4198448", "4198464", "4198480"]
    );
    assert_eq!(parsed["virtualTables"].as_array().unwrap().len(), 2);
    let first = &parsed["virtualTables"][0];
    assert!(first.get("rtti").is_none());
    assert_eq!(first["methods"].as_array().unwrap().len(), 3);
    assert_eq!(first["boundary"]["followingTable"], true);
    assert_eq!(first["objectWrites"][0]["instruction"], "4198480");
    assert_eq!(
        first["objectWrites"][0]["origin"],
        "STATIC_VIRTUAL_POINTER_WRITE_ORIGIN_CONTROL_FLOW"
    );
    assert_eq!(
        parsed["virtualTables"][1]["objectWrites"][0]["origin"],
        "STATIC_VIRTUAL_POINTER_WRITE_ORIGIN_BYTE_SCAN"
    );
    assert_eq!(
        parsed["virtualTables"][1]["objectWrites"][0]["displacement"],
        8
    );
}
#[tokio::test]
async fn exceptions_are_identical_through_direct_daemon_and_mcp_surfaces() {
    let parsed = static_surface_parity(&precision_fixtures::msvc_exceptions_image()).await;
    // The entry, two cleanups, two catches and the stub that hands the descriptor to the handler.
    assert_eq!(
        entries(&parsed),
        [
            "4198400", "4198432", "4198448", "4198464", "4198480", "4198496"
        ]
    );
    let exception = &parsed["exceptionFunctions"][0];
    assert_eq!(exception["descriptor"], "4202496");
    assert_eq!(exception["version"], "STATIC_EXCEPTION_VERSION_VC8");
    assert_eq!(exception["registrations"][0]["instruction"], "4198496");
    assert_eq!(exception["tries"][0]["catches"][0]["decoratedName"], ".H");
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_tool_calls_are_refused_and_oversized_lines_are_skipped_before_mutation() {
    use std::time::Duration;
    use tokio::io::AsyncWriteExt;

    let project = BinaryProject::new();
    let input = project.load_small_image();
    let mut command =
        tokio::process::Command::from(project.command(&["--api-request-size", "512", "mcp"]));
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let initialize = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"budget-test","version":"1"}
    }});
    let oversized = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{
        "name":"rename-function","arguments":{"element":element(&input),"newName":"x".repeat(600)}
    }});
    let lines = [
        initialize,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        oversized,
        json!({"jsonrpc":"2.0","id":"array","method":"tools/call","params":[]}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":[
            "rename-function",{"element":element(&input),"newName":"must_not_apply"}
        ]}),
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":false}),
        json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":null}),
        json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"status","arguments":null}}),
        json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"status","arguments":{}}}),
        json!({"jsonrpc":"2.0","id":3,"method":"ping"}),
    ];
    let mut stdin = child.stdin.take().unwrap();
    for line in lines {
        stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
    }
    drop(stdin);
    let output = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let responses: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(responses.iter().any(|response| response["id"] == 1));
    for id in [json!("array"), json!(4), json!(5), json!(6), json!(7)] {
        let matching = responses
            .iter()
            .filter(|response| response["id"] == id)
            .collect::<Vec<_>>();
        let [refusal] = matching.as_slice() else {
            panic!("expected exactly one refusal for {id}, got {responses:?}");
        };
        assert_eq!(refusal["error"]["code"], -32602, "{refusal}");
        assert!(refusal.get("result").is_none());
    }
    for id in [8, 3] {
        assert!(
            responses.iter().any(|response| response["id"] == id
                && response.get("result").is_some()
                && response["result"]["isError"] != true),
            "{responses:?}"
        );
    }
    assert!(!responses.iter().any(|response| response["id"] == 2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("api-request-size"));
    let address = text_address();
    let claims = project.succeed(&[
        "--output",
        "json",
        "get-claims",
        "--subject-address-input",
        &input,
        "--subject-address-stage",
        "runtime-image",
        "--subject-address-address",
        &address,
    ]);
    let claims: Value = serde_json::from_str(&claims).unwrap();
    assert_eq!(
        claims
            .get("claims")
            .and_then(Value::as_array)
            .map_or(0, Vec::len),
        0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn typed_decisions_have_identical_receipts_through_cli_daemon_and_mcp() {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let address = text_address();
    let identity = [
        "--client",
        "mcp",
        "--author",
        "alice",
        "--model",
        "exact-model",
        "--decision-origin",
        "llm",
    ];
    let mut decide = identity.to_vec();
    decide.extend([
        "--output",
        "json",
        "decide-fact",
        "--subject-address-input",
        &input,
        "--subject-address-stage",
        "runtime-image",
        "--subject-address-address",
        &address,
        "--value-no-return",
        "returns",
    ]);
    let direct = project.succeed(&decide);
    assert_eq!(project.succeed(&decide), direct);
    let daemon = DaemonProcess::start(&project, &[]);
    let mut served = vec!["--mode", "client"];
    served.extend_from_slice(&decide);
    assert_eq!(project.succeed(&served), direct);
    let arguments = json!({"subject":{"address":element(&input)}, "value":{"noReturn":"RETURN_BEHAVIOR_RETURNS"}});
    let mut client_identity = vec!["--mode", "client"];
    client_identity.extend_from_slice(&identity);
    let session = McpSession::start(&project, &client_identity).await;
    let forwarded = session.call("decide-fact", arguments.clone()).await;
    assert_eq!(forwarded.is_error, Some(false), "{forwarded:?}");
    assert_eq!(
        forwarded.structured_content,
        Some(serde_json::from_str(&direct).unwrap())
    );
    session.finish().await;
    daemon.kill();
    let session = McpSession::start(&project, &identity).await;
    let through_tool = session.call("decide-fact", arguments).await;
    assert_eq!(through_tool.is_error, Some(false), "{through_tool:?}");
    assert_eq!(
        through_tool.structured_content,
        forwarded.structured_content
    );
    session.finish().await;
    let files = project.entity_files();
    assert_eq!(files.len(), 1);
    let text = std::fs::read_to_string(&files[0]).unwrap();
    let retained: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0]["content"]["source"], "llm_decision");
}

#[tokio::test(flavor = "multi_thread")]
async fn policy_decisions_and_history_have_identical_cli_daemon_and_mcp_results() {
    let project = BinaryProject::new();
    let identity = [
        "--client",
        "mcp",
        "--author",
        "alice",
        "--decision-origin",
        "human",
    ];
    let mut command = identity.to_vec();
    command.extend([
        "--output",
        "json",
        "override-arbitration-policy",
        "--target-kind",
        "data-type",
        "--policy-combiner",
        "pick-one",
    ]);
    let direct = project.succeed(&command);
    assert_eq!(project.succeed(&command), direct);
    let arguments = json!({"target":{"kind":"FACT_KIND_DATA_TYPE"},"policy":{"combiner":"POLICY_COMBINER_PICK_ONE"}});
    let daemon = DaemonProcess::start(&project, &[]);
    let mut served = vec!["--mode", "client"];
    served.extend_from_slice(&command);
    assert_eq!(project.succeed(&served), direct);
    let mut served_identity = vec!["--mode", "client"];
    served_identity.extend_from_slice(&identity);
    let session = McpSession::start(&project, &served_identity).await;
    let forwarded = session
        .call("override-arbitration-policy", arguments.clone())
        .await;
    assert_eq!(forwarded.is_error, Some(false), "{forwarded:?}");
    assert_eq!(
        forwarded.structured_content,
        Some(serde_json::from_str(&direct).unwrap())
    );
    let served_query = session.call("get-arbitration-policy", json!({})).await;
    assert_eq!(served_query.is_error, Some(false), "{served_query:?}");
    session.finish().await;
    daemon.kill();
    let session = McpSession::start(&project, &identity).await;
    let by_tool = session.call("override-arbitration-policy", arguments).await;
    assert_eq!(by_tool.structured_content, forwarded.structured_content);
    assert_eq!(by_tool.is_error, Some(false), "{by_tool:?}");
    let query = session.call("get-arbitration-policy", json!({})).await;
    assert_eq!(query.structured_content, served_query.structured_content);
    session.finish().await;
    let direct_query = project.succeed(&["--output", "json", "get-arbitration-policy"]);
    let expected: Value = serde_json::from_str(&direct_query).unwrap();
    assert_eq!(
        query.structured_content.map(unmarked),
        Some(expected.clone())
    );
    assert_eq!(expected["policy"]["baseRows"].as_array().unwrap().len(), 11);
    assert_eq!(expected["policy"]["overrides"].as_array().unwrap().len(), 1);
    assert_eq!(
        expected["policy"]["overrides"][0]["decidedBy"]["complete"]["author"],
        "alice"
    );
    let daemon = DaemonProcess::start(&project, &[]);
    assert_eq!(
        project.succeed(&[
            "--mode",
            "client",
            "--output",
            "json",
            "get-arbitration-policy"
        ]),
        direct_query
    );
    daemon.kill();
}

fn named_conflict_project() -> (BinaryProject, Value) {
    let project = BinaryProject::new();
    let input = project.load_small_image();
    let address = text_address();
    for (author, name) in [("alice", "first"), ("bob", "second")] {
        project.succeed(&[
            "--client",
            "mcp",
            "--author",
            author,
            "--decision-origin",
            "human",
            "rename-function",
            "--element-input",
            &input,
            "--element-stage",
            "runtime-image",
            "--element-address",
            &address,
            "--new-name",
            name,
        ]);
    }
    let original: Value =
        serde_json::from_str(&project.succeed(&["--output", "json", "conflicts"])).unwrap();
    assert_eq!(original["conflicts"].as_array().unwrap().len(), 1);
    assert_eq!(
        original["details"][0]["current"]["claims"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    (project, original)
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_reviews_have_identical_cli_daemon_and_mcp_evidence_and_receipts() {
    let (project, original) = named_conflict_project();
    let conflict = original["details"][0]["id"].as_str().unwrap();
    let revision = original["details"][0]["current"]["revision"]
        .as_str()
        .unwrap();
    let identity = [
        "--client",
        "mcp",
        "--author",
        "reviewer",
        "--decision-origin",
        "human",
    ];
    let mut command = identity.to_vec();
    command.extend([
        "--output",
        "json",
        "acknowledge-conflict",
        "--conflict-id",
        conflict,
        "--expected-revision",
        revision,
    ]);
    let direct = project.succeed(&command);
    assert_eq!(project.succeed(&command), direct);
    let arguments = json!({"conflictId": conflict, "expectedRevision": revision});
    let daemon = DaemonProcess::start(&project, &[]);
    let mut served = vec!["--mode", "client"];
    served.extend_from_slice(&command);
    assert_eq!(project.succeed(&served), direct);
    let mut served_identity = vec!["--mode", "client"];
    served_identity.extend_from_slice(&identity);
    let session = McpSession::start(&project, &served_identity).await;
    let forwarded = session
        .call("acknowledge-conflict", arguments.clone())
        .await;
    assert_eq!(forwarded.is_error, Some(false), "{forwarded:?}");
    assert_eq!(
        forwarded.structured_content,
        Some(serde_json::from_str(&direct).unwrap())
    );
    let forwarded_query = session.call("conflicts", json!({})).await;
    assert_eq!(forwarded_query.is_error, Some(false), "{forwarded_query:?}");
    session.finish().await;
    daemon.kill();
    let session = McpSession::start(&project, &identity).await;
    let repeated = session.call("acknowledge-conflict", arguments).await;
    assert_eq!(repeated.is_error, Some(false), "{repeated:?}");
    assert_eq!(repeated.structured_content, forwarded.structured_content);
    let by_tool = session.call("conflicts", json!({})).await;
    assert_eq!(by_tool.is_error, Some(false), "{by_tool:?}");
    assert_eq!(
        by_tool.structured_content,
        forwarded_query.structured_content
    );
    session.finish().await;
    let direct_query = project.succeed(&["--output", "json", "conflicts"]);
    let reviewed: Value = serde_json::from_str(&direct_query).unwrap();
    assert_eq!(
        by_tool.structured_content.map(unmarked),
        Some(reviewed.clone())
    );
    assert_eq!(
        reviewed["conflicts"][0]["status"],
        "CONFLICT_STATUS_ACKNOWLEDGED"
    );
    assert_eq!(
        reviewed["details"][0]["reviews"].as_array().unwrap().len(),
        1
    );
    let evidence = &reviewed["details"][0]["reviews"][0]["evidence"];
    assert_eq!(
        evidence["claims"],
        original["details"][0]["current"]["claims"]
    );
    assert_eq!(
        evidence["policy"],
        original["details"][0]["current"]["policy"]
    );
    assert_eq!(evidence["revision"], revision);
    assert_eq!(
        reviewed["details"][0]["reviews"][0]["reviewedBy"]["complete"]["author"],
        "reviewer"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_resolution_has_identical_cli_daemon_and_mcp_actions_and_receipts() {
    let (project, original) = named_conflict_project();
    let current = &original["details"][0]["current"];
    let conflict = original["details"][0]["id"].as_str().unwrap();
    let revision = current["revision"].as_str().unwrap();
    let claim = current["claims"][0]["id"].as_str().unwrap();
    let identity = [
        "--client",
        "mcp",
        "--author",
        "reviewer",
        "--decision-origin",
        "human",
    ];
    let mut command = identity.to_vec();
    command.extend([
        "--output",
        "json",
        "resolve-conflict",
        "--conflict-id",
        conflict,
        "--expected-revision",
        revision,
        "--pick-claim",
        claim,
    ]);
    let direct = project.succeed(&command);
    assert_eq!(project.succeed(&command), direct);
    let arguments =
        json!({"conflictId": conflict, "expectedRevision": revision, "pickClaim": claim});
    let daemon = DaemonProcess::start(&project, &[]);
    let mut served = vec!["--mode", "client"];
    served.extend_from_slice(&command);
    assert_eq!(project.succeed(&served), direct);
    let mut served_identity = vec!["--mode", "client"];
    served_identity.extend_from_slice(&identity);
    let session = McpSession::start(&project, &served_identity).await;
    let forwarded = session.call("resolve-conflict", arguments.clone()).await;
    assert_eq!(forwarded.is_error, Some(false), "{forwarded:?}");
    assert_eq!(
        forwarded.structured_content,
        Some(serde_json::from_str(&direct).unwrap())
    );
    let forwarded_query = session.call("conflicts", json!({})).await;
    assert_eq!(forwarded_query.is_error, Some(false), "{forwarded_query:?}");
    session.finish().await;
    daemon.kill();
    let session = McpSession::start(&project, &identity).await;
    let repeated = session.call("resolve-conflict", arguments).await;
    assert_eq!(repeated.is_error, Some(false), "{repeated:?}");
    assert_eq!(repeated.structured_content, forwarded.structured_content);
    let by_tool = session.call("conflicts", json!({})).await;
    assert_eq!(by_tool.is_error, Some(false), "{by_tool:?}");
    assert_eq!(
        by_tool.structured_content,
        forwarded_query.structured_content
    );
    session.finish().await;
    let resolved: Value =
        serde_json::from_str(&project.succeed(&["--output", "json", "conflicts"])).unwrap();
    assert_eq!(
        by_tool.structured_content.map(unmarked),
        Some(resolved.clone())
    );
    let typed: precision_contract::precision::annotation::v1::ListConflictsResponse =
        serde_json::from_value(resolved.clone()).unwrap();
    assert_eq!(typed.conflicts.len(), 0);
    let review = &resolved["details"][0]["reviews"][0];
    let mut historical = current.clone();
    historical["conflict"]["status"] = json!("CONFLICT_STATUS_SUPERSEDED");
    assert_eq!(review["evidence"], historical);
    assert_eq!(review["reviewedBy"]["complete"]["author"], "reviewer");
    let action = &review["resolution"]["claims"]["claims"][0];
    assert_eq!(action["decision"]["conflict"], conflict);
    assert_eq!(
        action["decision"]["predecessors"].as_array().unwrap().len(),
        2
    );
    let receipt: Value = serde_json::from_str(&direct).unwrap();
    let sequence = receipt["receipt"]["sequence"].as_str().unwrap();
    project.succeed(&["undo", "--sequence", sequence]);
    let undone: Value =
        serde_json::from_str(&project.succeed(&["--output", "json", "conflicts"])).unwrap();
    assert_eq!(undone, original);
    project.succeed(&["redo", "--sequence", sequence]);
    let redone: Value =
        serde_json::from_str(&project.succeed(&["--output", "json", "conflicts"])).unwrap();
    assert_eq!(redone, resolved);
}

#[tokio::test(flavor = "multi_thread")]
async fn source_controls_have_identical_cli_daemon_and_mcp_history_and_undo() {
    let (project, original) = named_conflict_project();
    let originals: Vec<_> = project
        .entity_files()
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(&path).unwrap();
            (path, bytes)
        })
        .collect();
    let identity = [
        "--client",
        "mcp",
        "--author",
        "reviewer",
        "--decision-origin",
        "human",
    ];
    let mut command = identity.to_vec();
    command.extend([
        "--output",
        "json",
        "set-source-activation",
        "--selector-source",
        "human-decision",
        "--selector-target-kind",
        "name",
        "--activation",
        "disabled",
    ]);
    let direct = project.succeed(&command);
    assert_eq!(project.succeed(&command), direct);
    let arguments = json!({"selector":{"source":"SOURCE_CLASS_HUMAN_DECISION","target":{"kind":"FACT_KIND_NAME"}},"activation":"SOURCE_ACTIVATION_DISABLED"});
    let daemon = DaemonProcess::start(&project, &[]);
    let mut served = vec!["--mode", "client"];
    served.extend_from_slice(&command);
    assert_eq!(project.succeed(&served), direct);
    let mut served_identity = vec!["--mode", "client"];
    served_identity.extend_from_slice(&identity);
    let session = McpSession::start(&project, &served_identity).await;
    let forwarded = session
        .call("set-source-activation", arguments.clone())
        .await;
    assert_eq!(forwarded.is_error, Some(false), "{forwarded:?}");
    assert_eq!(
        forwarded.structured_content,
        Some(serde_json::from_str(&direct).unwrap())
    );
    let policy = session.call("get-arbitration-policy", json!({})).await;
    assert_eq!(policy.is_error, Some(false), "{policy:?}");
    session.finish().await;
    daemon.kill();
    let session = McpSession::start(&project, &identity).await;
    let repeated = session.call("set-source-activation", arguments).await;
    assert_eq!(repeated.is_error, Some(false), "{repeated:?}");
    assert_eq!(repeated.structured_content, forwarded.structured_content);
    let restarted = session.call("get-arbitration-policy", json!({})).await;
    assert_eq!(restarted.structured_content, policy.structured_content);
    session.finish().await;
    let direct_policy: Value =
        serde_json::from_str(&project.succeed(&["--output", "json", "get-arbitration-policy"]))
            .unwrap();
    assert_eq!(
        policy.structured_content.map(unmarked),
        Some(direct_policy.clone())
    );
    let entry = &direct_policy["policy"]["sourceOverrides"][0];
    assert_eq!(entry["selector"]["source"], "SOURCE_CLASS_HUMAN_DECISION");
    assert_eq!(entry["activation"], "SOURCE_ACTIVATION_DISABLED");
    assert_eq!(entry["decidedBy"]["complete"]["author"], "reviewer");
    let after: precision_contract::precision::annotation::v1::ListConflictsResponse =
        serde_json::from_str(&project.succeed(&["--output", "json", "conflicts"])).unwrap();
    assert_eq!(after.conflicts, []);
    for (path, bytes) in &originals {
        assert_eq!(std::fs::read(path).unwrap(), *bytes);
    }
    let receipt: Value = serde_json::from_str(&direct).unwrap();
    let sequence = receipt["receipt"]["sequence"].as_str().unwrap();
    project.succeed(&["undo", "--sequence", sequence]);
    let undone: Value =
        serde_json::from_str(&project.succeed(&["--output", "json", "conflicts"])).unwrap();
    assert_eq!(undone, original);
    project.succeed(&["redo", "--sequence", sequence]);
    let redone: Value =
        serde_json::from_str(&project.succeed(&["--output", "json", "get-arbitration-policy"]))
            .unwrap();
    assert_eq!(redone, direct_policy);
    for (path, bytes) in &originals {
        assert_eq!(std::fs::read(path).unwrap(), *bytes);
    }
}
