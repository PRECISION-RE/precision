//! P2 gate 8, G8.4 for the project open: the stack the stored-bytes codec is entered at when the project, its journal
//! and its operations are opened over a store that holds a published namespace.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use precision_journal::stack_probe;
use precision_project_format::STORED_ROOT_STACK_BYTES;
use precision_resource_bounds::ResourceBounds;

use super::super::support::{counting_parts, open};
use super::support::selected_native;
use crate::support::Workspace;

/// Stack of the smallest production thread: the 1 MiB main thread of the binary (see the journal test of the same
/// gate).
const SMALLEST_PRODUCTION_STACK_BYTES: usize = 1024 * 1024;

#[test]
fn the_open_of_a_project_over_a_published_catalogue_leaves_the_codec_its_proven_stack() {
    let workspace = Workspace::new();
    let (operations, _, _) = selected_native(&workspace);
    operations.end_session().unwrap();
    drop(operations);

    stack_probe::reset();
    let entry = stack_probe::address();
    let reopened = open(
        &workspace,
        counting_parts(&Arc::new(AtomicUsize::new(0))),
        ResourceBounds::default(),
    );
    let codec_entry = stack_probe::lowest_entry().expect("the open validated a stored header");
    drop(reopened);

    let caller_depth = entry - codec_entry;
    eprintln!(
        "G8.4 project: caller depth at the codec entry {caller_depth} bytes, proven codec stack {STORED_ROOT_STACK_BYTES}"
    );
    assert!(
        caller_depth + STORED_ROOT_STACK_BYTES < SMALLEST_PRODUCTION_STACK_BYTES,
        "the caller chain of the project open ({caller_depth} bytes) and the codec ({STORED_ROOT_STACK_BYTES}) fit \
         the smallest production stack"
    );
}
