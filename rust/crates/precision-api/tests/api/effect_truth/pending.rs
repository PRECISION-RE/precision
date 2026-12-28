//! Only materializing the recorded change may write an entity during analysis.

use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use precision_api::{RawCall, connect_service};
use precision_fixtures::ProjectDirectory;
use precision_project_format::constants::{ENTITIES_DIRECTORY, PROJECT_DIRECTORY};
use precision_registry::OperationRegistry;
use precision_resource_bounds::ResourceBounds;
use precision_transport::LocalTransport;
use serde_json::json;

use super::{
    StoreWrite, call, changed, files, forbidden, human, open, prepare, request, store_path,
    take_writes,
};

/// Windows readers may keep reading but cannot replace the shared file.
const SHARE_READ: u32 = 1;

fn named_entity(root: &Path) -> PathBuf {
    let entities = root.join(PROJECT_DIRECTORY).join(ENTITIES_DIRECTORY);
    let name = br#""name":"callee""#;
    let paths: Vec<_> = files(root)
        .into_iter()
        .filter_map(|(path, state)| {
            let (_, _, bytes) = state?;
            (path.starts_with(&entities) && bytes.windows(name.len()).any(|part| part == name))
                .then_some(path)
        })
        .collect();
    let [path] = paths.try_into().expect("exactly one callee");
    path
}

#[tokio::test]
async fn analysis_finishes_a_recorded_change_once_without_adding_a_journal_entry() {
    check_pending_change(false).await;
    check_pending_change(true).await;
}

async fn check_pending_change(bodyless: bool) {
    let directory = ProjectDirectory::new();
    let prepared = prepare(&directory).await;
    let opened = open(&directory);
    let journal = opened.api.operations().project().journal();
    let first = journal.last_sequence().unwrap();
    let entity = named_entity(directory.root());
    let held = OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(&entity)
        .unwrap();
    let (mut body, _) = request("annotations", &prepared, &opened);
    body["text"] = json!("resume_pending");
    let bounds = ResourceBounds::builder().api_response_size_bytes(1).build();
    let limited = LocalTransport::in_process(connect_service(opened.api.dispatcher(), &bounds));
    let answer = RawCall::send(
        if bodyless {
            &limited
        } else {
            &opened.transport
        },
        &human("cli", "alice"),
        "/precision.annotation.v1.AnnotationService/CommentAddress",
        &body.to_string(),
    )
    .await;
    drop(held);
    let failure = answer.unwrap_err();
    if bodyless {
        assert_eq!(failure.code(), "unavailable", "{failure:?}");
        assert_eq!(failure.message(), None);
        assert_eq!(
            failure.remedy(),
            Some(precision_api::constants::CHECK_BEFORE_RETRY)
        );
    } else {
        assert!(
            failure
                .remedy()
                .is_some_and(|text| text.contains("This command is recorded")),
            "{failure:?}"
        );
    }
    let recorded = journal.last_sequence().unwrap();
    assert_eq!(Some(recorded), first.next());
    assert_eq!(journal.materialized_through().unwrap(), first);
    assert!(
        !std::fs::read_to_string(&entity)
            .unwrap()
            .contains("resume_pending")
    );

    let registry = OperationRegistry::embedded().unwrap();
    let analysis = registry.by_cli_name("analyze-static").unwrap();
    let store = store_path(directory.root());
    drop(take_writes(&store));
    let before = files(directory.root());
    let input = json!({ "input": prepared.input });
    call(&opened, &analysis.path(), &input).await.unwrap();
    let writes = take_writes(&store);
    assert_eq!(
        forbidden(analysis, &writes),
        [&StoreWrite::Materialized],
        "{writes:?}"
    );
    assert!(writes.contains(&StoreWrite::Commit));
    assert_eq!(journal.last_sequence().unwrap(), recorded);
    assert_eq!(journal.materialized_through().unwrap(), recorded);
    let mut changes = changed(&before, &files(directory.root()));
    changes.remove(&store);
    assert_eq!(changes, std::collections::BTreeSet::from([entity.clone()]));
    assert_eq!(
        std::fs::read_to_string(&entity)
            .unwrap()
            .matches("resume_pending")
            .count(),
        1
    );

    call(&opened, &analysis.path(), &input).await.unwrap();
    assert_eq!(
        forbidden(analysis, &take_writes(&store)),
        Vec::<&StoreWrite>::new()
    );
    assert_eq!(journal.last_sequence().unwrap(), recorded);
}
