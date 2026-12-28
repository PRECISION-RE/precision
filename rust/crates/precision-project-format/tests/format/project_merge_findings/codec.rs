use precision_binary_model::InputIdentity;
use precision_project_format::{MergeRecord, encode_record};
use precision_resource_bounds::ResourceBounds;

use crate::common::merge_provenance;

#[test]
fn a_project_aggregate_canonically_retains_the_lost_semantic_subject() {
    let input = InputIdentity::of_content(b"lost input");
    let value = serde_json::json!({
        "merge": {
            "kind": "project_evaluation",
            "comparison": {
                "parents": ["a".repeat(40), "b".repeat(40)],
                "committed": "a".repeat(40),
                "subjects": [{
                    "kind": "input_evaluation",
                    "input": input,
                    "base": false,
                    "comparison": {
                        "parents": [false, true],
                        "recomputed": true,
                        "committed": false,
                        "has_recomputed_record": false,
                    },
                }],
            },
        },
        "provenance": [merge_provenance('c')],
    });
    let bounds = ResourceBounds::default();
    let bytes = encode_record(&value).unwrap();
    let record = MergeRecord::parse(&bytes, &bounds).unwrap();
    assert_eq!(record.evidence().path(), "precision/project.json");
    assert_eq!(record.to_bytes_bounded(&bounds).unwrap(), bytes);
    let decoded: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        decoded["merge"]["comparison"]["subjects"][0]["input"],
        serde_json::json!(input)
    );
}
