//! Who may undo and redo what, through the tool of an agent and the command line of a human on one project.

use precision_binary_model::InputIdentity;
use precision_fixtures::{SMALL_IMAGE_TEXT_ADDRESS, small_image};
use rmcp::model::CallToolResult;
use serde_json::{Value, json};

use crate::support::{BinaryProject, McpSession, text_of};

/// Offsets in the code of the small image, one for each function a test names.
const FIRST: u64 = 0;
const SECOND: u64 = 1;
const THIRD: u64 = 2;

/// One project with its input, driven by the command line of a human.
struct Ownership {
    project: BinaryProject,
    input: String,
    level: &'static str,
}

impl Ownership {
    fn new(level: &'static str) -> Self {
        let project = BinaryProject::new();
        let input = project.load_small_image();
        Self {
            project,
            input,
            level,
        }
    }

    /// The tool server of an agent that states `model`, which shares the project with later commands.
    async fn agent(&self, model: &str) -> McpSession {
        McpSession::start(
            &self.project,
            &["--tracking-level", self.level, "--model", model],
        )
        .await
    }

    /// Runs a command of the human and reads its JSON answer.
    fn human(&self, arguments: &[&str]) -> Value {
        let mut all = vec!["--tracking-level", self.level, "--output", "json"];
        all.extend_from_slice(arguments);
        serde_json::from_str(&self.project.succeed(&all)).unwrap()
    }

    fn element_arguments<'a>(&'a self, address: &'a str) -> [&'a str; 6] {
        [
            "--element-input",
            &self.input,
            "--element-stage",
            "runtime-image",
            "--element-address",
            address,
        ]
    }

    /// Entry of the rename a human makes, with the identity `identity` states.
    fn human_rename(&self, identity: &[&str], offset: u64, name: &str) -> String {
        let address = address(offset);
        let mut arguments = identity.to_vec();
        arguments.push("rename-function");
        arguments.extend(self.element_arguments(&address));
        arguments.extend(["--new-name", name]);
        sequence_of(&self.human(&arguments))
    }

    fn name(&self, offset: u64) -> Option<String> {
        let address = address(offset);
        let mut arguments = vec!["annotations"];
        arguments.extend(self.element_arguments(&address));
        self.human(&arguments)["primary"]["name"]
            .as_str()
            .map(str::to_owned)
    }

    async fn agent_rename(&self, session: &McpSession, offset: u64, name: &str) -> String {
        let element = json!({
            "input": self.input, "stage": "IMAGE_STAGE_RUNTIME_IMAGE", "address": address(offset)
        });
        let renamed = session
            .call(
                "rename-function",
                json!({ "element": element, "newName": name }),
            )
            .await;
        succeeded(&renamed)
    }
}

fn address(offset: u64) -> String {
    (SMALL_IMAGE_TEXT_ADDRESS + offset).to_string()
}

fn sequence_of(answer: &Value) -> String {
    answer["receipt"]["sequence"].as_str().unwrap().to_owned()
}

fn succeeded(result: &CallToolResult) -> String {
    assert_eq!(result.is_error, Some(false), "{result:?}");
    sequence_of(result.structured_content.as_ref().unwrap())
}

/// The code of a refusal, and the next step it names.
fn refused(result: &CallToolResult) -> (String, String) {
    assert_eq!(result.is_error, Some(true), "{result:?}");
    let refusal: Value = serde_json::from_str(&text_of(result)).unwrap();
    let remedy = refusal["remedy"].as_str().unwrap_or_default().to_owned();
    (refusal["code"].as_str().unwrap().to_owned(), remedy)
}

/// The sentence of a refusal, which the server marks as a text that may quote others.
fn sentence(result: &CallToolResult) -> String {
    let refusal: Value = serde_json::from_str(&text_of(result)).unwrap();
    refusal["message"]["mixedText"].as_str().unwrap().to_owned()
}

/// A refusal of `code` whose sentence holds `said`.
fn assert_said(result: &CallToolResult, code: &str, said: &str) {
    assert_eq!(refused(result).0, code, "{result:?}");
    assert!(
        sentence(result).contains(said),
        "{said} is missing from {result:?}"
    );
}

/// A refusal of `code` whose remedy names `step`.
fn assert_refused(result: &CallToolResult, code: &str, step: &str) {
    let (found, remedy) = refused(result);
    assert_eq!(found, code, "{result:?}");
    assert!(remedy.contains(step), "{step} is missing from {result:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_leaves_every_decision_of_a_human_in_place() {
    let ownership = Ownership::new("complete");
    let agent = ownership.agent("model-one").await;

    // Undo without a target after the human renamed the same function.
    ownership.agent_rename(&agent, FIRST, "parse_header").await;
    let decided = ownership.human_rename(&[], FIRST, "load_save");
    assert_refused(
        &agent.call("undo", json!({})).await,
        "aborted",
        "Undo the later change",
    );
    assert_refused(
        &agent.call("undo", json!({ "sequence": decided })).await,
        "permission_denied",
        "human",
    );
    assert_eq!(ownership.name(FIRST).as_deref(), Some("load_save"));

    // Redo after the human undid a rename of the agent.
    let guessed = ownership.agent_rename(&agent, SECOND, "guess").await;
    ownership.human(&["undo", "--sequence", &guessed]);
    assert_refused(
        &agent.call("redo", json!({})).await,
        "failed_precondition",
        "human",
    );
    assert_refused(
        &agent.call("redo", json!({ "sequence": guessed })).await,
        "permission_denied",
        "human",
    );
    assert_eq!(ownership.name(SECOND), None);

    // Undo of the redo of a human.
    ownership.human(&["redo", "--sequence", &guessed]);
    assert_refused(
        &agent.call("undo", json!({ "sequence": guessed })).await,
        "permission_denied",
        "human",
    );
    assert_eq!(ownership.name(SECOND).as_deref(), Some("guess"));

    // A policy change and a conflict acknowledgement as targets.
    let policy = sequence_of(&ownership.human(&[
        "set-source-activation",
        "--selector-source",
        "llm-decision",
        "--selector-target-kind",
        "comment",
        "--activation",
        "disabled",
    ]));
    let kept = ownership.human(&["get-arbitration-policy"]);
    assert_refused(
        &agent.call("undo", json!({ "sequence": policy })).await,
        "permission_denied",
        "human",
    );
    assert_eq!(ownership.human(&["get-arbitration-policy"]), kept);

    for (author, name) in [("alice", "first"), ("bob", "second")] {
        ownership.human_rename(&["--author", author], THIRD, name);
    }
    let conflict = ownership.human(&["conflicts"])["details"][0].clone();
    let acknowledged = sequence_of(&ownership.human(&[
        "acknowledge-conflict",
        "--conflict-id",
        conflict["id"].as_str().unwrap(),
        "--expected-revision",
        conflict["current"]["revision"].as_str().unwrap(),
    ]));
    let reviewed = ownership.human(&["conflicts"]);
    assert_refused(
        &agent
            .call("undo", json!({ "sequence": acknowledged }))
            .await,
        "permission_denied",
        "human",
    );
    assert_eq!(ownership.human(&["conflicts"]), reviewed);
    agent.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_takes_back_its_own_edit_and_no_other() {
    let ownership = Ownership::new("complete");
    let agent = ownership.agent("model-one").await;
    ownership.agent_rename(&agent, FIRST, "own_name").await;
    ownership.human_rename(&[], SECOND, "human_later");

    succeeded(&agent.call("undo", json!({})).await);
    assert_eq!(ownership.name(FIRST), None);
    assert_eq!(ownership.name(SECOND).as_deref(), Some("human_later"));
    assert_refused(
        &agent.call("undo", json!({})).await,
        "failed_precondition",
        "human",
    );
    succeeded(&agent.call("redo", json!({})).await);
    assert_eq!(ownership.name(FIRST).as_deref(), Some("own_name"));
    agent.finish().await;

    // Another identity owns none of it.
    let other = ownership.agent("model-two").await;
    assert_refused(
        &other.call("undo", json!({})).await,
        "failed_precondition",
        "human",
    );
    assert_eq!(ownership.name(FIRST).as_deref(), Some("own_name"));
    other.finish().await;

    // A human takes back the entry of an agent.
    ownership.human(&["undo"]);
    ownership.human(&["undo"]);
    assert_eq!(ownership.name(FIRST), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_minimal_tracking_level_tells_a_human_decision_by_its_source_class() {
    let ownership = Ownership::new("minimal");
    let agent = ownership.agent("model-one").await;
    // The human states the client of the agent, so the records differ by the source class alone.
    let decided = ownership.human_rename(&["--client", "mcp"], FIRST, "decided");
    let guessed = ownership.agent_rename(&agent, SECOND, "guess").await;

    assert_refused(
        &agent.call("undo", json!({ "sequence": decided })).await,
        "permission_denied",
        "human",
    );
    succeeded(&agent.call("undo", json!({})).await);
    assert_eq!(ownership.name(SECOND), None);
    assert_eq!(ownership.name(FIRST).as_deref(), Some("decided"));

    // An undo records no origin at this level, so the agent does not take it for its own.
    assert_refused(
        &agent.call("redo", json!({ "sequence": guessed })).await,
        "permission_denied",
        "human",
    );
    ownership.human(&["--client", "mcp", "redo", "--sequence", &guessed]);
    assert_eq!(ownership.name(SECOND).as_deref(), Some("guess"));
    assert_refused(
        &agent.call("undo", json!({ "sequence": guessed })).await,
        "permission_denied",
        "human",
    );
    assert_eq!(ownership.name(SECOND).as_deref(), Some("guess"));
    agent.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_refusal_without_a_target_says_that_a_human_reversed_the_change() {
    let ownership = Ownership::new("complete");
    let agent = ownership.agent("model-one").await;
    let guessed = ownership.agent_rename(&agent, FIRST, "guess").await;

    ownership.human(&["undo", "--sequence", &guessed]);
    let redo = agent.call("redo", json!({})).await;
    assert_said(&redo, "failed_precondition", "nothing this caller may redo");
    assert_said(&redo, "failed_precondition", "was made by a human");

    ownership.human(&["redo", "--sequence", &guessed]);
    let undo = agent.call("undo", json!({})).await;
    assert_said(&undo, "failed_precondition", "nothing this caller may undo");
    assert_said(&undo, "failed_precondition", "was made by a human");
    assert_eq!(ownership.name(FIRST).as_deref(), Some("guess"));
    // The step the sentence names is one the command line takes.
    assert_said(
        &undo,
        "failed_precondition",
        &format!("a human undoes the entry {guessed}"),
    );
    ownership.human(&["undo", "--sequence", &guessed]);
    assert_eq!(ownership.name(FIRST), None);
    ownership.human(&["redo", "--sequence", &guessed]);

    let instructions = agent.client.peer_info().unwrap().instructions.clone();
    let instructions = instructions.unwrap();
    assert!(
        instructions.contains("`undo` and `redo` reverse only changes recorded as its own"),
        "{instructions}"
    );
    agent.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_does_not_undo_its_load_under_the_names_a_human_gave() {
    let project = BinaryProject::new();
    let path = project.small_image_path();
    let input = InputIdentity::of_content(&small_image()).to_string();
    let ownership = Ownership {
        project,
        input,
        level: "complete",
    };
    let agent = ownership.agent("model-one").await;
    let loaded = agent
        .call("load", json!({ "path": path.to_string_lossy() }))
        .await;
    assert_eq!(loaded.is_error, Some(false), "{loaded:?}");
    ownership.human_rename(&[], FIRST, "decided");

    let undo = agent.call("undo", json!({})).await;

    assert_said(&undo, "failed_precondition", "loaded the input");
    assert_said(&undo, "failed_precondition", "(count: 1)");
    assert!(refused(&undo).1.contains("human"), "{undo:?}");
    assert_eq!(ownership.name(FIRST).as_deref(), Some("decided"));
    agent.finish().await;
}
