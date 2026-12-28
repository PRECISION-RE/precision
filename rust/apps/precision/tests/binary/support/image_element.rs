use serde_json::{Value, json};

pub(crate) fn element(input: &str) -> Value {
    json!({ "input": input, "stage": "IMAGE_STAGE_RUNTIME_IMAGE", "address": "4198400" })
}
