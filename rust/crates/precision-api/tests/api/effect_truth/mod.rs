//! Check the effects of every declared read on a new session over a real project.
//! The store records requests for a writer, including transactions that never commit.
//! Snapshots measure lasting changes. A pass such as disassemble-linear may create and clear
//! an in-flight marker between the snapshots.

mod files;
mod log;
mod opened;
#[cfg(windows)]
mod pending;
mod prepared;
mod recording_store;
mod recording_writer;
mod store_write;

use precision_api::RawCall;
use precision_contract_projection::EffectClass;
use precision_fixtures::ProjectDirectory;
use precision_journal::constants::{CACHE_RESULTS_TABLE, CACHE_STAMPS_TABLE};
use precision_operations::constants::IN_FLIGHT_FILE_NAME;
use precision_project::constants::LOCAL_STATE_DIRECTORY;
use precision_registry::{OperationRegistry, RegisteredOperation};
use serde_json::{Value, json};

use self::files::{changed, files, store_path};
use self::log::take_writes;
use self::opened::{Opened, open};
use self::prepared::{prepare, request};
use self::store_write::StoreWrite;
use crate::support::human;

async fn call(opened: &Opened, path: &str, body: &Value) -> Result<Value, String> {
    let who = human("cli", "alice");
    RawCall::send(&opened.transport, &who, path, &body.to_string())
        .await
        .map(|answer| serde_json::from_str(&answer).unwrap())
        .map_err(|failure| failure.code().to_owned())
}

/// In a session without pending entries, publishing a report may update its payload and stamp only.
fn forbidden<'a>(operation: &RegisteredOperation, writes: &'a [StoreWrite]) -> Vec<&'a StoreWrite> {
    let memo_tables = [CACHE_RESULTS_TABLE.as_str(), CACHE_STAMPS_TABLE.as_str()];
    writes
        .iter()
        .filter(|write| match (operation.caches_report(), write) {
            (true, StoreWrite::Acquired | StoreWrite::Commit) => false,
            (true, StoreWrite::Put(table) | StoreWrite::Delete(table)) => {
                !memo_tables.contains(&table.as_str())
            }
            _ => true,
        })
        .collect()
}

/// Observe one operation, starting after session opening so its own writes stand out.
async fn watched(
    directory: &ProjectDirectory,
    operation: &RegisteredOperation,
    opened: &Opened,
    (body, refusal): (Value, Option<&str>),
) -> Vec<String> {
    let name = operation.cli_name();
    let store = store_path(directory.root());
    drop(take_writes(&store));
    let before = files(directory.root());

    let answer = call(opened, &operation.path(), &body).await;

    let writes = take_writes(&store);
    let after = files(directory.root());
    match refusal {
        Some(code) => assert_eq!(
            answer.as_ref().err().map(String::as_str),
            Some(code),
            "{name}"
        ),
        None => assert!(answer.is_ok(), "{name}: {answer:?}"),
    }
    let mut found: Vec<String> = forbidden(operation, &writes)
        .into_iter()
        .map(|write| format!("{name} writes the store: {write:?}"))
        .collect();
    let memo_kept = operation.caches_report() && writes.contains(&StoreWrite::Commit);
    found.extend(
        changed(&before, &after)
            .into_iter()
            .filter(|path| !(memo_kept && *path == store))
            .map(|path| format!("{name} writes the file {}", path.display())),
    );
    let record = directory
        .root()
        .join(LOCAL_STATE_DIRECTORY)
        .join(IN_FLIGHT_FILE_NAME);
    assert!(!record.try_exists().unwrap(), "{name} left a running pass");
    found
}

#[tokio::test]
async fn each_declared_read_respects_its_store_and_file_effects() {
    let directory = ProjectDirectory::new();
    let prepared = prepare(&directory).await;
    let registry = OperationRegistry::embedded().unwrap();
    let mut found = Vec::new();
    let mut run = 0;
    for operation in registry
        .operations()
        .iter()
        .filter(|operation| operation.effect() == EffectClass::Read)
    {
        let opened = open(&directory);
        let query = request(operation.cli_name(), &prepared, &opened);
        found.extend(watched(&directory, operation, &opened, query).await);
        run += 1;
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
    assert!(run > 0);
}

#[tokio::test]
async fn reading_existing_evidence_also_leaves_the_store_and_tree_unchanged() {
    let directory = ProjectDirectory::new();
    let opened = open(&directory);
    let (address, _) = crate::support::evidence::stored_evidence(
        &directory,
        opened.api.operations().project().journal(),
    );
    let registry = OperationRegistry::embedded().unwrap();
    let operation = registry.by_cli_name("examined-evidence").unwrap();
    let query = (json!({ "evidenceAddress": address }), None);
    let found = watched(&directory, operation, &opened, query).await;
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[tokio::test]
async fn a_fresh_report_really_writes_the_cache_and_the_same_writes_would_fail_a_pure_read() {
    let directory = ProjectDirectory::new();
    let prepared = prepare(&directory).await;
    let registry = OperationRegistry::embedded().unwrap();
    let analysis = registry.by_cli_name("analyze-static").unwrap();
    let query = registry.by_cli_name("list-functions").unwrap();
    let minimum = 7;
    let body = json!({ "input": prepared.input, "minimumStringCharacters": minimum });
    let opened = open(&directory);
    let store = store_path(directory.root());
    drop(take_writes(&store));
    let before = files(directory.root());

    call(&opened, &analysis.path(), &body).await.unwrap();

    let writes = take_writes(&store);
    assert!(analysis.caches_report());
    assert!(query.is_read_only());
    for table in [CACHE_RESULTS_TABLE, CACHE_STAMPS_TABLE] {
        assert!(
            writes.contains(&StoreWrite::Put(table.as_str().to_owned())),
            "{writes:?}"
        );
    }
    assert!(writes.contains(&StoreWrite::Commit), "{writes:?}");
    assert_eq!(forbidden(analysis, &writes), Vec::<&StoreWrite>::new());
    assert_eq!(forbidden(query, &writes).len(), writes.len());
    let after = files(directory.root());
    for path in changed(&before, &after) {
        assert_eq!(path, store);
    }

    drop(opened);
    let reopened = open(&directory);
    let report = reopened
        .api
        .operations()
        .analyze_static_cached(prepared.input.parse().unwrap(), &[], minimum)
        .unwrap()
        .continue_value()
        .expect("the stored report can be read");
    assert!(matches!(
        report.cache(),
        precision_operations::StaticCacheOutcome::Hit { .. }
    ));
}
