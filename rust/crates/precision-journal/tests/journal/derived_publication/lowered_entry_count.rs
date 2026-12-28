//! A namespace whose rows exceed an entry count lowered after its admission does not refuse the open or an append.

use precision_claims::SourceClass;
use precision_journal::AppendRequest;
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;
use precision_store_redb::RedbStore;

use super::support::{call_then_memory_code, publish_unselected};
use crate::common::{Project, assert_edit, name_claim, person};

#[test]
fn an_unselected_namespace_above_a_lowered_entry_count_refuses_neither_the_open_nor_an_append() {
    let project = Project::new();
    let Project { directory, journal } = project;
    drop(journal);
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    let journal = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("open completed");
    publish_unselected(&journal, &call_then_memory_code());
    publish_unselected(&journal, &[0x90, 0xc3]);
    drop(journal);
    let lowered = ResourceBounds::builder().entry_count(1).build();
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    let reopened = crate::common::open_journal(store, directory.path(), lowered)
        .unwrap()
        .continue_value()
        .expect("open completed");
    reopened
        .append(
            &AppendRequest::builder()
                .attribution(person())
                .edits(vec![assert_edit(&name_claim(
                    1,
                    "lowered-entry-count",
                    SourceClass::DebugInformation,
                ))])
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("append completed");
}
