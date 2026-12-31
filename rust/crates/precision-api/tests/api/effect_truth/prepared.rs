use precision_fixtures::ProjectDirectory;
use serde_json::{Value, json};

use super::{
    call,
    opened::{Opened, open},
};
use crate::support::query_images::{CALLEE, DIRECT_CALL, SLOT, reference_image};

/// What the reads are asked about: the loaded input and the identities the preparation made.
pub(super) struct Prepared {
    pub(super) input: String,
    claim: String,
    namespace: String,
}

/// Loads the image, analyses it, publishes a native analysis of it and records decisions about it.
pub(super) async fn prepare(directory: &ProjectDirectory) -> Prepared {
    let opened = open(directory);
    let path = directory.root().join("read.exe");
    std::fs::write(&path, reference_image()).unwrap();
    let analysis = "/precision.analysis.v1.AnalysisService";
    let native = "/precision.analysis.v1.NativeAnalysisService";
    let annotation = "/precision.annotation.v1.AnnotationService";
    let loaded = call(
        &opened,
        &format!("{analysis}/LoadInput"),
        &json!({ "path": path.to_str().unwrap() }),
    )
    .await
    .unwrap();
    let input = loaded["input"].as_str().unwrap().to_owned();
    call(
        &opened,
        &format!("{analysis}/AnalyzeStatic"),
        &json!({ "input": input }),
    )
    .await
    .unwrap();
    let produced = call(
        &opened,
        &format!("{native}/ProduceNativeAnalysis"),
        &json!({ "parameters": { "input": input } }),
    )
    .await
    .unwrap();
    let renamed = call(
        &opened,
        &format!("{annotation}/RenameFunction"),
        &json!({ "element": element(&input, CALLEE), "newName": "callee" }),
    )
    .await
    .unwrap();
    Prepared {
        claim: renamed["receipt"]["claimId"].as_str().unwrap().to_owned(),
        namespace: produced["result"]["namespaceId"]
            .as_str()
            .unwrap()
            .to_owned(),
        input,
    }
}

fn element(input: &str, address: u64) -> Value {
    json!({ "input": input, "stage": "IMAGE_STAGE_RUNTIME_IMAGE", "address": address.to_string() })
}

fn queried(address: u64) -> Value {
    json!({ "stage": "IMAGE_STAGE_RUNTIME_IMAGE", "address": address.to_string() })
}

/// The request of the read `name`, with the code it is refused with where this project holds nothing to answer.
pub(super) fn request(
    name: &str,
    prepared: &Prepared,
    opened: &Opened,
) -> (Value, Option<&'static str>) {
    let input = &prepared.input;
    let of_input = json!({ "input": input });
    let subject = json!({ "subject": { "address": element(input, CALLEE) } });
    let section = json!({ "input": input, "section": ".text" });
    let namespace = &prepared.namespace;
    let body = match name {
        "status"
        | "analysis-status"
        | "list-native-namespaces"
        | "list-native-selections"
        | "list-native-invocations"
        | "get-arbitration-policy"
        | "conflicts"
        | "tasks"
        | "get-store-admission" => json!({}),
        "sections" | "imports" | "exports" | "relocations" | "tls-callbacks"
        | "load-configuration" | "analyze-static" | "list-functions" | "search-strings" => of_input,
        "disassemble-linear" | "compare-decoders" => section,
        "annotations" => json!({ "element": element(input, CALLEE) }),
        "get-facts" | "get-claims" => subject,
        "list-native-namespace-claims" => json!({ "namespaceId": namespace }),
        "list-native-namespace-evidence" => {
            json!({ "namespaceId": namespace, "kind": "NATIVE_EVIDENCE_KIND_READ" })
        }
        "list-native-claim-owners" => json!({ "claimId": prepared.claim }),
        "task" => {
            // Task handles belong to the server that actually receives the query.
            let task = opened
                .api
                .tasks()
                .submit("done", |_, _| Ok("{}".to_owned()))
                .unwrap();
            json!({ "taskId": task.id() })
        }
        "references-to" => json!({ "input": input, "address": queried(SLOT) }),
        "references-from" => json!({ "input": input, "address": queried(DIRECT_CALL) }),
        "containing-function" | "disassemble-function" => {
            json!({ "input": input, "address": queried(CALLEE) })
        }
        "disassemble-range" => {
            json!({ "input": input, "first": queried(DIRECT_CALL), "last": queried(CALLEE) })
        }
        "examined-evidence" => {
            return (
                json!({ "evidenceAddress": "0".repeat(64) }),
                Some("not_found"),
            );
        }
        other => panic!("state how the read operation {other} is called"),
    };
    (body, None)
}
