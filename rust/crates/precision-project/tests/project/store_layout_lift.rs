//! The store layout lift of a project: a store the build refuses is lifted on the operator's decision, and a store
//! that cannot be lifted is left as it is.

use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation,
};
use precision_journal::JournalError;
use precision_project::{
    OpenAttempt, OpenOutcome, ProjectError, check_store_layout, lift_store_layout,
    lift_store_layout_on,
};
use precision_store::{Store, StoreWriter, TableName};
use precision_store_redb::RedbStore;
use precision_version_control_gix::GixVersionControl;

use crate::common::{TestProject, Workspace, expect_completed, options, with_opening_memory};

/// Key of the layout selector in the journal state table.
const LAYOUT_SELECTOR: &[u8] = b"layout-selector";

fn attempt_open(
    workspace: &Workspace,
) -> Result<OpenAttempt<RedbStore, GixVersionControl>, ProjectError> {
    with_opening_memory(options(), |options, memory| {
        TestProject::open_or_hold(
            workspace.root(),
            workspace.connector(),
            options,
            memory,
            &|| Ok(()),
        )
    })
    .map(expect_completed)
}

fn human() -> AttributionRecord {
    AttributionRecord::builder()
        .client(ClientName::new("cli").unwrap())
        .author(AuthorName::new("operator").unwrap())
        .build()
}

/// A workspace whose project was created and closed, and whose layout selector is then damaged.
fn refused_workspace() -> Workspace {
    let workspace = Workspace::new();
    drop(workspace.open());
    let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .put(TableName::new("state").unwrap(), LAYOUT_SELECTOR, &[1])
        .unwrap();
    writer.commit().unwrap();
    drop(store);
    workspace
}

#[test]
fn a_refused_project_is_lifted_and_opens_again() {
    let workspace = refused_workspace();
    let refused = workspace.try_open(options()).map(|_| ()).unwrap_err();
    assert!(
        matches!(
            refused,
            ProjectError::Journal(JournalError::LayoutSelectorRefused { .. })
        ),
        "{refused:?}"
    );
    let lifted = lift_store_layout::<RedbStore, _>(
        workspace.root(),
        &workspace.connector(),
        &options(),
        &human(),
    )
    .unwrap();
    assert_eq!(lifted.ordinal, 1);
    let (project, report) = workspace.open();
    assert!(!report.created());
    assert_eq!(
        expect_completed(project.journal().analysis_summary().unwrap()).namespace_count,
        0
    );
}

#[test]
fn an_llm_origin_lift_is_refused_and_the_project_stays_refused() {
    let workspace = refused_workspace();
    let who = AttributionRecord::builder()
        .client(ClientName::new("agent").unwrap())
        .author(AuthorName::new("operator").unwrap())
        .llm(LlmParticipation::new(None, DecisionOrigin::Llm))
        .build();
    let refused = lift_store_layout::<RedbStore, _>(
        workspace.root(),
        &workspace.connector(),
        &options(),
        &who,
    )
    .unwrap_err();
    assert!(
        matches!(
            refused,
            ProjectError::Journal(JournalError::StoreLayoutLiftRequiresHuman)
        ),
        "{refused:?}"
    );
    assert!(
        workspace.try_open(options()).is_err(),
        "the refused store is unchanged"
    );
}

#[test]
fn a_directory_without_a_store_is_not_a_project_and_creates_no_store() {
    let workspace = Workspace::new();
    let refused = lift_store_layout::<RedbStore, _>(
        workspace.root(),
        &workspace.connector(),
        &options(),
        &human(),
    )
    .unwrap_err();
    assert!(
        matches!(refused, ProjectError::NotAProject { .. }),
        "{refused:?}"
    );
    assert!(!workspace.root().join(".precision/state.redb").exists());
}

#[test]
fn a_store_another_process_holds_is_not_lifted() {
    let workspace = Workspace::new();
    let (project, _) = workspace.open();
    let refused = lift_store_layout::<RedbStore, _>(
        workspace.root(),
        &workspace.connector(),
        &options(),
        &human(),
    )
    .unwrap_err();
    assert!(
        matches!(refused, ProjectError::StoreHeld { .. }),
        "{refused:?}"
    );
    drop(project);
}

#[test]
fn a_held_refused_store_is_checked_lifted_and_opened_without_being_released() {
    let workspace = refused_workspace();
    let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
    let refused = check_store_layout(&store).unwrap_err();
    assert!(
        matches!(
            refused,
            ProjectError::Journal(JournalError::LayoutSelectorRefused { .. })
        ),
        "{refused:?}"
    );
    // While the store is held no other open of it succeeds, before and after the lift.
    let rival = || RedbStore::open(&workspace.root().join(".precision/state.redb"));
    assert!(rival().is_err(), "the store is held");
    let lifted = lift_store_layout_on(&store, &options(), &human()).unwrap();
    assert_eq!(lifted.ordinal, 1);
    assert!(rival().is_err(), "the store is still held after the lift");
    check_store_layout(&store).unwrap();
    let opened = expect_completed(
        with_opening_memory(options(), |options, memory| {
            TestProject::open_on(
                workspace.root(),
                store,
                workspace.connector(),
                options,
                memory,
                &|| Ok(()),
            )
        })
        .unwrap(),
    );
    assert!(
        matches!(opened, OpenOutcome::Opened { .. }),
        "the held store opens in place"
    );
}

#[test]
fn a_held_store_the_build_admits_is_not_lifted() {
    let workspace = Workspace::new();
    drop(workspace.open());
    let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
    check_store_layout(&store).unwrap();
    let refused = lift_store_layout_on(&store, &options(), &human()).unwrap_err();
    assert!(
        matches!(
            refused,
            ProjectError::Journal(JournalError::StoreLayoutNotRefused { .. })
        ),
        "{refused:?}"
    );
}

#[test]
fn a_refused_project_is_held_by_the_attempt_that_found_it_and_opens_after_the_lift() {
    let workspace = refused_workspace();
    let attempt = attempt_open(&workspace).unwrap();
    let OpenAttempt::Refused(refused) = attempt else {
        panic!("the refused project was opened");
    };
    assert!(
        matches!(
            refused.refusal(),
            JournalError::LayoutSelectorRefused { .. }
        ),
        "{:?}",
        refused.refusal()
    );
    assert_eq!(
        refused.refusal().store_layout_refusal_kind(),
        Some("layout-selector")
    );
    assert!(
        RedbStore::open(&workspace.root().join(".precision/state.redb")).is_err(),
        "the attempt holds the refused store"
    );
    lift_store_layout_on(refused.store(), &options(), &human()).unwrap();
    let (store, opening_options) = refused.into_store_and_options();
    let opened = expect_completed(
        with_opening_memory(opening_options, |options, memory| {
            TestProject::open_on(
                workspace.root(),
                store,
                workspace.connector(),
                options,
                memory,
                &|| Ok(()),
            )
        })
        .unwrap(),
    );
    assert!(matches!(opened, OpenOutcome::Opened { .. }));
}

#[test]
fn an_admitted_project_opens_through_the_attempt_and_a_held_one_is_reported_as_held() {
    let workspace = Workspace::new();
    let attempt = attempt_open(&workspace).unwrap();
    let OpenAttempt::Opened(OpenOutcome::Opened { project, .. }) = attempt else {
        panic!("an admitted project did not open");
    };
    let second = attempt_open(&workspace).unwrap();
    assert!(
        matches!(second, OpenAttempt::Opened(OpenOutcome::AlreadyOpen)),
        "{second:?}"
    );
    drop(project);
}

#[test]
fn a_schema_failure_no_lift_remedies_is_an_error_and_not_a_held_store() {
    let workspace = refused_workspace();
    let store = RedbStore::open(&workspace.root().join(".precision/state.redb")).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .put(TableName::new("state").unwrap(), b"schema", b"9.9.9")
        .unwrap();
    writer.commit().unwrap();
    drop(store);
    let failure = attempt_open(&workspace).unwrap_err();
    assert!(
        matches!(
            failure,
            ProjectError::Journal(JournalError::SchemaTooNew { .. })
        ),
        "{failure:?}"
    );
}
