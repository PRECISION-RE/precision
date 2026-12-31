//! An entry an earlier command left pending, and an analysis over it.
//!
//! The entry stays pending because a program holds its file with a Windows share mode.

use super::super::super::support::{counting_parts, open};
use crate::support::{TestOperations, Workspace, complete_status, element, human};
use precision_binary_model::InputIdentity;
use precision_operations::OperationError;
use precision_pass_host::Cancellation;
use precision_resource_bounds::ResourceBounds;
use std::ops::ControlFlow;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// What a comment left pending says.
const PENDING_TEXT: &str = "left_pending";

/// Operations with one comment written and a second left pending by a held file.
/// With them the input, the entity file and what it held then.
fn with_a_pending_entry(
    workspace: &Workspace,
    calls: &Arc<AtomicUsize>,
) -> (TestOperations, InputIdentity, PathBuf, Vec<u8>) {
    let operations = open(workspace, counting_parts(calls), ResourceBounds::default());
    let (path, input) = workspace.write_image("pending.exe");
    let who = human("native-test", "alice");
    operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .unwrap();
    let place = element(input, precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS);
    operations
        .comment_address(place, "written_first", &who)
        .unwrap()
        .continue_value()
        .unwrap();
    let entity = file_holding(&workspace.root().join("precision"), "written_first").unwrap();
    // Sharing the reads alone: the file can be read and cannot be replaced.
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(&entity)
        .unwrap();
    let pending = operations.comment_address(place, PENDING_TEXT, &who);
    drop(held);
    assert!(pending.is_err(), "{pending:?}");
    let journal = operations.project().journal();
    assert!(journal.materialized_through().unwrap() < journal.last_sequence().unwrap());
    let content = std::fs::read(&entity).unwrap();
    (operations, input, entity, content)
}

fn file_holding(directory: &Path, text: &str) -> Option<PathBuf> {
    std::fs::read_dir(directory)
        .ok()?
        .flatten()
        .find_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                file_holding(&path, text)
            } else {
                std::fs::read_to_string(&path)
                    .is_ok_and(|content| content.contains(text))
                    .then_some(path)
            }
        })
}

#[test]
fn a_cancelled_analysis_leaves_the_pending_entry_of_an_earlier_command_unwritten() {
    for before_it_starts in [true, false] {
        let workspace = Workspace::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let (operations, input, entity, content) = with_a_pending_entry(&workspace, &calls);
        let journal = operations.project().journal();
        let written = journal.materialized_through().unwrap();
        let call = Cancellation::new();
        if before_it_starts {
            call.request();
        }

        let cancelled = call.enter(|| {
            if before_it_starts {
                !matches!(
                    operations.analyze_static_cached(input, &[], 4),
                    Ok(ControlFlow::Continue(_))
                )
            } else {
                !matches!(
                    operations.produce_native_with(input, &[], 4, |_, _| {
                        call.request();
                        Ok::<_, OperationError>(ControlFlow::Continue(()))
                    }),
                    Ok(ControlFlow::Continue(_))
                )
            }
        });

        assert!(cancelled, "{before_it_starts}");
        assert!(call.stopped(), "{before_it_starts}");
        assert_eq!(
            std::fs::read(&entity).unwrap(),
            content,
            "{before_it_starts}"
        );
        assert_eq!(
            journal.materialized_through().unwrap(),
            written,
            "{before_it_starts}"
        );
        // A call nobody cancels finishes what was recorded.
        operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .unwrap();
        assert!(
            std::fs::read_to_string(&entity)
                .unwrap()
                .contains(PENDING_TEXT)
        );
        assert_eq!(
            journal.materialized_through().unwrap(),
            journal.last_sequence().unwrap()
        );
    }
}

#[test]
fn a_file_another_program_changed_or_holds_refuses_the_analysis_and_nothing_is_published() {
    for changed in [true, false] {
        let workspace = Workspace::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let (operations, input, entity, mut content) = with_a_pending_entry(&workspace, &calls);
        let before = complete_status(&operations).unwrap();
        let computed = calls.load(Ordering::SeqCst);
        let held = if changed {
            content.push(b'\n');
            std::fs::write(&entity, &content).unwrap();
            None
        } else {
            Some(
                std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .open(&entity)
                    .unwrap(),
            )
        };

        let refused = operations.analyze_static_cached(input, &[], 4);

        assert!(refused.is_err(), "{changed}: {refused:?}");
        assert_eq!(std::fs::read(&entity).unwrap(), content, "{changed}");
        assert_eq!(
            complete_status(&operations).unwrap().catalog,
            before.catalog
        );
        // A changed file is seen by the look at the start, before any instruction is decoded.
        if changed {
            assert_eq!(calls.load(Ordering::SeqCst), computed);
        }
        drop(held);
    }
}
