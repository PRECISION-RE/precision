use precision_project_format::{MergeRecord, encode_record};
use precision_resource_bounds::ResourceBounds;

mod admission;
mod attempts;
mod common;
mod integration;
mod resources;
mod sides;
mod unavailable;

#[test]
fn canonical_not_evaluable_record_retains_original_merge_and_evaluator_version() {
    let value = serde_json::json!({
        "merge": {
            "kind": "not_evaluable",
            "failure": {"kind": "manifest_absent", "revision": "c".repeat(40)}
        },
        "provenance": [{
            "merge": "c".repeat(40),
            "parents": ["a".repeat(40), "b".repeat(40)],
            "author": null,
            "committer": null,
            "recompute_version": "0.0.21"
        }]
    });
    let bytes = encode_record(&value).unwrap();
    let record = MergeRecord::parse(&bytes, &ResourceBounds::default()).unwrap();
    assert_eq!(
        record.to_bytes_bounded(&ResourceBounds::default()).unwrap(),
        bytes
    );
    assert_eq!(record.provenance()[0].merge().as_str(), "c".repeat(40));
    assert_eq!(
        record.provenance()[0].recompute_version().as_str(),
        "0.0.21"
    );
}
