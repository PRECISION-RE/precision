//! P2 gate 8, G8.4 for the journal: the stack the stored-bytes codec is entered at, on the thread that opens the
//! catalogue, leaves the codec its proven stack inside the smallest stack a production thread has.

use precision_journal::stack_probe;
use precision_project_format::STORED_ROOT_STACK_BYTES;
use precision_resource_bounds::ResourceBounds;
use precision_store::Store as _;
use precision_store_redb::RedbStore;

use super::support::{call_then_memory_code, publish_unselected};
use crate::common::Project;

/// Stack of the smallest production thread: the main thread of the binary, whose `SizeOfStackReserve` is 1 MiB in
/// the built executable (the linker default; the repository sets no stack option). Tokio workers have 2 MiB.
const SMALLEST_PRODUCTION_STACK_BYTES: usize = 1024 * 1024;

#[test]
fn the_open_of_a_published_catalogue_enters_the_codec_with_the_proven_stack_to_spare() {
    let project = Project::new();
    publish_unselected(&project.journal, &call_then_memory_code());
    let Project { directory, journal } = project;
    drop(journal);

    stack_probe::reset();
    let entry = stack_probe::address();
    let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
    let reopened = crate::common::open_journal(store, directory.path(), ResourceBounds::default())
        .unwrap()
        .continue_value()
        .expect("open completed");
    let codec_entry = stack_probe::lowest_entry().expect("the open validated a stored source");
    drop(reopened);

    let caller_depth = entry - codec_entry;
    eprintln!(
        "G8.4 journal: caller depth at the codec entry {caller_depth} bytes, proven codec stack {STORED_ROOT_STACK_BYTES}"
    );
    assert!(
        caller_depth + STORED_ROOT_STACK_BYTES < SMALLEST_PRODUCTION_STACK_BYTES,
        "the caller chain of the journal open ({caller_depth} bytes) and the codec ({STORED_ROOT_STACK_BYTES}) fit \
         the smallest production stack"
    );
}
