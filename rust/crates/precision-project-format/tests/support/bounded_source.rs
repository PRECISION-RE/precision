#![cfg(test)]

use precision_wire_model::SourceModel;

#[path = "source_workspace.rs"]
mod source_workspace;

/// Checks a complete source larger than its scratch budget with a live admitted sibling.
pub(super) fn assert_bounded_source<Model: SourceModel>(
    bytes: &[u8],
    pass_memory_bytes: u64,
    sibling_bytes: u64,
    receipt_label: &str,
) {
    assert_bounded_source_against::<Model>(
        bytes,
        bytes,
        pass_memory_bytes,
        sibling_bytes,
        receipt_label,
    );
}

/// Checks bounded source residency against independently prepared canonical bytes.
pub(super) fn assert_bounded_source_against<Model: SourceModel>(
    bytes: &[u8],
    expected: &[u8],
    pass_memory_bytes: u64,
    sibling_bytes: u64,
    receipt_label: &str,
) {
    source_workspace::assert_bounded_source_with_workspace::<Model>(
        bytes,
        expected,
        pass_memory_bytes,
        pass_memory_bytes,
        sibling_bytes,
        receipt_label,
    );
}
