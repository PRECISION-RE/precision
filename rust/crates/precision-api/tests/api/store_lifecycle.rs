//! The store lifecycle operations: an admitted store reports itself admitted and has nothing to lift, and a store this
//! build refuses is served by the maintenance API, which tells the typed refusal, refuses every project operation with
//! it, and lifts it on a human decision.

use std::sync::Arc;

use connectrpc::ErrorCode;
use connectrpc::client::ClientConfig;
use precision_api::{
    MaintenanceApi, ReadmissionFailure, ReadmissionFailureClass, SwitchableDispatcher,
};
use precision_attribution::AttributionRecord;
use precision_contract::precision::project::v1::{GetStatusRequest, ProjectServiceClient};
use precision_contract::precision::store::v1::get_store_admission_response::Admission;
use precision_contract::precision::store::v1::{
    GetStoreAdmissionRequest, LiftStoreLayoutRequest, StoreLifecycleServiceClient,
};
use precision_fixtures::ProjectDirectory;
use precision_project::OpenOptions;
use precision_registry::OperationRegistry;
use precision_store::{SharedStore, Store, StoreWriter, TableName};
use precision_store_redb::RedbStore;
use precision_transport::LocalTransport;

use crate::support::{Harness, human, llm};

/// Key of the layout selector in the journal state table.
const LAYOUT_SELECTOR: &[u8] = b"layout-selector";

fn client_config(who: &AttributionRecord) -> ClientConfig {
    Harness::config(who)
}

fn lifecycle(
    transport: &LocalTransport,
    who: &AttributionRecord,
) -> StoreLifecycleServiceClient<LocalTransport> {
    StoreLifecycleServiceClient::new(transport.clone(), client_config(who))
}

/// A project directory whose project was created and closed, and whose layout selector is then damaged.
fn refused_directory() -> ProjectDirectory {
    let directory = Harness::new().into_directory();
    let store = RedbStore::open(&directory.root().join(".precision/state.redb")).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .put(TableName::new("state").unwrap(), LAYOUT_SELECTOR, &[1])
        .unwrap();
    writer.commit().unwrap();
    directory
}

/// The refused store of `directory`, held by the attempt that found it.
fn refused_store<S: Store>(directory: &ProjectDirectory) -> precision_project::RefusedStore<S> {
    let connector =
        precision_version_control_gix::GixVersionControl::open(directory.root()).unwrap();
    let options = OpenOptions::builder().build();
    let std::ops::ControlFlow::Continue(authority) =
        precision_project::OpenAuthority::new(&options).unwrap()
    else {
        panic!("unexpected stop");
    };
    let memory = authority.memory();
    let attempt = precision_project::Project::<S, precision_version_control_gix::GixVersionControl>::open_or_hold(
        directory.root(),
        connector,
        options,
        &memory,
        &|| authority.checkpoint(),
    )
    .unwrap();
    let std::ops::ControlFlow::Continue(precision_project::OpenAttempt::Refused(refused)) = attempt
    else {
        panic!("the damaged store is refused");
    };
    refused
}

fn maintenance(
    directory: &ProjectDirectory,
) -> (
    MaintenanceApi<SharedStore<RedbStore>>,
    precision_api::LiftSignal,
) {
    MaintenanceApi::new(
        refused_store(directory),
        &OperationRegistry::embedded().unwrap(),
    )
}

#[tokio::test]
async fn an_admitted_store_reports_itself_admitted() {
    let harness = Harness::new();
    let who = human("cli", "alice");

    let response = lifecycle(&harness.transport, &who)
        .get_store_admission(GetStoreAdmissionRequest::default())
        .await
        .unwrap()
        .into_owned();

    assert!(matches!(response.admission, Some(Admission::Admitted(_))));
}

#[tokio::test]
async fn a_lift_of_an_admitted_store_is_refused_by_a_typed_precondition() {
    let harness = Harness::new();
    let who = human("cli", "alice");

    let refused = lifecycle(&harness.transport, &who)
        .lift_store_layout(LiftStoreLayoutRequest::default())
        .await
        .unwrap_err();

    assert_eq!(refused.code, ErrorCode::FailedPrecondition);
    assert!(
        refused
            .message
            .as_deref()
            .is_some_and(|message| message.contains("no refusal to lift")),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_lift_that_states_a_language_model_decision_is_refused_before_anything_else() {
    let harness = Harness::new();
    let who = llm("mcp", "alice", "exact-model");

    let refused = lifecycle(&harness.transport, &who)
        .lift_store_layout(LiftStoreLayoutRequest::default())
        .await
        .unwrap_err();

    assert_eq!(refused.code, ErrorCode::PermissionDenied);
}

#[tokio::test]
async fn a_maintenance_api_reports_the_typed_refusal_of_the_store_it_holds() {
    let directory = refused_directory();
    let (api, _signal) = maintenance(&directory);
    let transport = LocalTransport::in_process(api.service());

    let response = lifecycle(&transport, &human("cli", "alice"))
        .get_store_admission(GetStoreAdmissionRequest::default())
        .await
        .unwrap()
        .into_owned();

    let Some(Admission::Refused(refusal)) = response.admission else {
        panic!("the store is refused: {response:?}");
    };
    assert_eq!(refusal.kind, "layout-selector");
    assert!(
        refusal.evidence.contains("refused unchanged"),
        "{refusal:?}"
    );
    assert!(
        refusal.remedy.contains("precision lift-store-layout"),
        "{refusal:?}"
    );
}

#[tokio::test]
async fn a_project_operation_on_a_maintenance_api_returns_the_typed_refusal_and_not_a_transport_error()
 {
    let directory = refused_directory();
    let (api, _signal) = maintenance(&directory);
    let transport = LocalTransport::in_process(api.service());

    let refused = ProjectServiceClient::new(transport, Harness::anonymous_config())
        .get_status(GetStatusRequest::default())
        .await
        .unwrap_err();

    assert_eq!(refused.code, ErrorCode::FailedPrecondition);
    let message = refused.message.as_deref().unwrap_or_default();
    assert!(message.contains("refused unchanged"), "{refused:?}");
    assert!(
        message.contains("precision lift-store-layout"),
        "{refused:?}"
    );
    assert_eq!(
        refused
            .details
            .iter()
            .map(|detail| detail.type_url.as_str())
            .collect::<Vec<_>>(),
        ["precision.store.v1.StoreLayoutRefusal"],
        "the refusal travels as a typed detail"
    );
    assert!(refused.details.iter().all(|detail| detail.value.is_some()));
}

#[tokio::test]
async fn a_language_model_lift_is_refused_and_the_store_stays_refused() {
    let directory = refused_directory();
    let (api, mut signal) = maintenance(&directory);
    let transport = LocalTransport::in_process(api.service());
    let who = llm("mcp", "alice", "exact-model");

    let refused = lifecycle(&transport, &who)
        .lift_store_layout(LiftStoreLayoutRequest::default())
        .await
        .unwrap_err();

    assert_eq!(refused.code, ErrorCode::PermissionDenied);
    let after = lifecycle(&transport, &human("cli", "alice"))
        .get_store_admission(GetStoreAdmissionRequest::default())
        .await
        .unwrap()
        .into_owned();
    assert!(matches!(after.admission, Some(Admission::Refused(_))));
    assert!(
        futures_util_poll_pending(&mut signal),
        "no lift was signalled"
    );
}

/// Whether the signal is still pending, polled once without a waker that does anything.
fn futures_util_poll_pending(signal: &mut precision_api::LiftSignal) -> bool {
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};
    matches!(
        Pin::new(signal).poll(&mut Context::from_waker(Waker::noop())),
        Poll::Pending
    )
}

#[tokio::test]
async fn a_human_lift_discards_the_derived_representation_signals_and_lets_the_project_open_over_the_held_store()
 {
    let directory = refused_directory();
    let (api, signal) = maintenance(&directory);
    let transport = LocalTransport::in_process(api.service());
    let who = human("cli", "alice");

    let lifted = lifecycle(&transport, &who)
        .lift_store_layout(LiftStoreLayoutRequest::default())
        .await
        .unwrap()
        .into_owned();

    assert_eq!(lifted.ordinal, 1);
    assert!(signal.await, "the lift is signalled");
    let window = lifecycle(&transport, &who)
        .get_store_admission(GetStoreAdmissionRequest::default())
        .await
        .unwrap_err();
    assert_eq!(
        window.code,
        ErrorCode::Unavailable,
        "between the lift and the opening of the project the store is not yet served"
    );
    let store = api.state().share_store().expect("the store is still held");
    assert!(
        RedbStore::open(&directory.root().join(".precision/state.redb")).is_err(),
        "the lift and the take never release the store"
    );
    let connector =
        precision_version_control_gix::GixVersionControl::open(directory.root()).unwrap();
    let options = OpenOptions::builder().build();
    let authority = precision_project::OpenAuthority::new(&options)
        .unwrap()
        .continue_value()
        .expect("test opening authority prepared");
    let memory = authority.memory();
    let opened = precision_project::Project::open_on(
        directory.root(),
        store,
        connector,
        options,
        &memory,
        &|| authority.checkpoint(),
    )
    .unwrap();
    assert!(matches!(
        opened,
        std::ops::ControlFlow::Continue(precision_project::OpenOutcome::Opened { .. })
    ));
    api.state().release();
    let late = lifecycle(&transport, &who)
        .get_store_admission(GetStoreAdmissionRequest::default())
        .await
        .unwrap_err();
    assert_eq!(
        late.code,
        ErrorCode::Unavailable,
        "a request after the store was taken back is told the project is opening"
    );
}

#[tokio::test]
async fn a_switchable_dispatcher_serves_the_target_current_at_each_request() {
    let directory = refused_directory();
    let (api, _signal) = maintenance(&directory);
    let harness = Harness::new();
    let switchable = SwitchableDispatcher::new(Arc::new(api.request_target()));
    let service = precision_api::connect_switchable_service(
        switchable.clone(),
        harness.api.operations().bounds(),
    );
    let transport = LocalTransport::in_process(service);
    let who = human("cli", "alice");

    let before = ProjectServiceClient::new(transport.clone(), Harness::anonymous_config())
        .get_status(GetStatusRequest::default())
        .await
        .unwrap_err();
    switchable.switch(Arc::new(harness.api.request_target()));
    let after = ProjectServiceClient::new(transport.clone(), Harness::anonymous_config())
        .get_status(GetStatusRequest::default())
        .await;

    assert_eq!(before.code, ErrorCode::FailedPrecondition);
    assert!(after.is_ok(), "{after:?}");
    let admission = lifecycle(&transport, &who)
        .get_store_admission(GetStoreAdmissionRequest::default())
        .await
        .unwrap()
        .into_owned();
    assert!(matches!(admission.admission, Some(Admission::Admitted(_))));
}

#[tokio::test]
async fn a_request_keeps_its_selected_target_after_readmission() {
    use http_body_util::BodyExt as _;
    use tower::Service as _;

    let directory = refused_directory();
    let (api, _signal) = maintenance(&directory);
    let harness = Harness::new();
    let switchable = SwitchableDispatcher::new(Arc::new(api.request_target()));
    let mut service = precision_api::connect_switchable_service(
        switchable.clone(),
        harness.api.operations().bounds(),
    );
    let request = || {
        http::Request::post("/precision.project.v1.ProjectService/GetStatus")
            .header(http::header::CONTENT_TYPE, "application/proto")
            .body(connectrpc::client::full_body(bytes::Bytes::new()))
            .unwrap()
    };
    let refused = service.call(request());
    switchable.switch(Arc::new(harness.api.request_target()));
    let refused = refused.await.unwrap();
    let admitted = service.call(request()).await.unwrap();
    assert!(!refused.status().is_success());
    let body = refused.into_body().collect().await.unwrap().to_bytes();
    let error: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(error["code"], "failed_precondition");
    assert!(admitted.status().is_success());
}

#[tokio::test]
async fn a_request_uses_the_selected_targets_request_limit() {
    use http_body_util::BodyExt as _;
    use tower::Service as _;

    let restrictive = Harness::with_config(
        precision_operations::OperationsConfig::builder()
            .bounds(
                precision_resource_bounds::ResourceBounds::builder()
                    .api_request_size_bytes(2)
                    .build(),
            )
            .build(),
    );
    let permissive = Harness::new();
    let switchable = SwitchableDispatcher::new(Arc::new(restrictive.api.request_target()));
    let mut service = precision_api::connect_switchable_service(
        switchable.clone(),
        permissive.api.operations().bounds(),
    );
    let request = || {
        http::Request::post("/precision.project.v1.ProjectService/GetStatus")
            .header(http::header::CONTENT_TYPE, "application/json")
            .body(connectrpc::client::full_body(bytes::Bytes::from_static(
                b"{} ",
            )))
            .unwrap()
    };
    let restricted = service.call(request());
    switchable.switch(Arc::new(permissive.api.request_target()));
    let restricted = restricted.await.unwrap();
    let allowed = service.call(request()).await.unwrap();
    let body = restricted.into_body().collect().await.unwrap().to_bytes();
    let error: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(error["code"], "resource_exhausted");
    assert!(allowed.status().is_success());
}

/// A cause whose text carries a path, as the errors of a project do.
#[derive(Debug, thiserror::Error)]
#[error("cannot read {SECRET_PATH}")]
struct PathCause;

const SECRET_PATH: &str = "C:/users/alice/secret/project.json";

#[tokio::test]
async fn a_stopped_readmission_keeps_the_store_and_reports_noncompletion() {
    let directory = refused_directory();
    let (api, signal) = maintenance(&directory);
    let transport = LocalTransport::in_process(api.service());
    lifecycle(&transport, &human("cli", "alice"))
        .lift_store_layout(LiftStoreLayoutRequest::default())
        .await
        .unwrap();
    assert!(signal.await);
    api.state().record_readmission_stopped();
    assert!(RedbStore::open(&directory.root().join(".precision/state.redb")).is_err());
    let stopped = ProjectServiceClient::new(transport, Harness::anonymous_config())
        .get_status(GetStatusRequest::default())
        .await
        .unwrap_err();
    assert_eq!(stopped.code, ErrorCode::Canceled);
    assert!(
        stopped
            .message
            .as_deref()
            .unwrap_or_default()
            .contains("server stopped")
    );
}

#[tokio::test]
async fn a_failed_readmission_keeps_the_store_held_and_every_project_operation_hears_its_class() {
    let directory = refused_directory();
    let (api, signal) = maintenance(&directory);
    let transport = LocalTransport::in_process(api.service());
    lifecycle(&transport, &human("cli", "alice"))
        .lift_store_layout(LiftStoreLayoutRequest::default())
        .await
        .unwrap();
    assert!(signal.await);

    // The opening that failed worked on a clone and dropped it with the failure.
    drop(api.state().share_store().expect("the store is held"));
    let kept = api
        .state()
        .record_readmission_failure(ReadmissionFailure::new(
            ReadmissionFailureClass::Project,
            PathCause,
        ));

    assert!(
        RedbStore::open(&directory.root().join(".precision/state.redb")).is_err(),
        "the failed opening did not release the store"
    );
    let refused = ProjectServiceClient::new(transport.clone(), Harness::anonymous_config())
        .get_status(GetStatusRequest::default())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::FailedPrecondition);
    let message = refused.message.as_deref().unwrap_or_default();
    assert!(
        message.contains("cannot be opened") && message.contains("project"),
        "the client hears the class of the cause: {refused:?}"
    );
    assert!(
        !message.contains("secret") && !message.contains("alice"),
        "the client hears no path: {message}"
    );
    let source = std::error::Error::source(&*kept).expect("the failure keeps its cause");
    assert_eq!(
        source.to_string(),
        format!("cannot read {SECRET_PATH}"),
        "the cause stays typed on the failure, for the process that logs it"
    );
}

#[tokio::test]
async fn the_admission_after_a_failed_readmission_is_the_failure_and_never_admitted() {
    let directory = refused_directory();
    let (api, signal) = maintenance(&directory);
    let transport = LocalTransport::in_process(api.service());
    let who = human("cli", "alice");
    lifecycle(&transport, &who)
        .lift_store_layout(LiftStoreLayoutRequest::default())
        .await
        .unwrap();
    assert!(signal.await);
    api.state()
        .record_readmission_failure(ReadmissionFailure::new(
            ReadmissionFailureClass::Project,
            PathCause,
        ));

    let admission = lifecycle(&transport, &who)
        .get_store_admission(GetStoreAdmissionRequest::default())
        .await
        .unwrap_err();

    assert_eq!(admission.code, ErrorCode::FailedPrecondition);
    let message = admission.message.as_deref().unwrap_or_default();
    assert!(
        message.contains("cannot be opened") && !message.contains("secret"),
        "{admission:?}"
    );
}

#[tokio::test]
async fn an_opening_that_ended_without_an_answer_is_told_to_every_project_operation_as_a_failure() {
    let directory = refused_directory();
    let (api, signal) = maintenance(&directory);
    let transport = LocalTransport::in_process(api.service());
    lifecycle(&transport, &human("cli", "alice"))
        .lift_store_layout(LiftStoreLayoutRequest::default())
        .await
        .unwrap();
    assert!(signal.await);
    let before = ProjectServiceClient::new(transport.clone(), Harness::anonymous_config())
        .get_status(GetStatusRequest::default())
        .await
        .unwrap_err();
    assert_eq!(
        before.code,
        ErrorCode::Unavailable,
        "the opening is pending"
    );

    api.state()
        .record_readmission_failure(ReadmissionFailure::unfinished(
            "the opening panicked: secret detail".to_owned(),
        ));

    let after = ProjectServiceClient::new(transport.clone(), Harness::anonymous_config())
        .get_status(GetStatusRequest::default())
        .await
        .unwrap_err();
    assert_eq!(
        after.code,
        ErrorCode::FailedPrecondition,
        "a failed opening is no longer told to retry"
    );
    let message = after.message.as_deref().unwrap_or_default();
    assert!(
        message.contains("unfinished") && !message.contains("secret"),
        "{after:?}"
    );
}

#[test]
fn the_contract_documents_every_kind_of_refusal_the_server_answers() {
    let contract = include_str!("../../../../../proto/precision/store/v1/store.proto");
    for kind in [
        "store-layout",
        "layout-control",
        "layout-selector",
        "family-descriptor",
        "namespace-route",
        "namespace-fence",
        precision_api::constants::STORE_UNCLASSIFIED_KIND,
        precision_api::constants::STORE_REOPEN_KIND,
    ] {
        assert!(
            contract.contains(&format!("`{kind}`")),
            "the contract does not document the kind {kind}"
        );
    }
}

/// A store whose commit fails the way an engine commit does, and which then keeps the contract of the store: every
/// later write is refused until the store is reopened.
#[derive(Clone)]
struct FailingCommitStore {
    inner: SharedStore<RedbStore>,
    failed: Arc<std::sync::atomic::AtomicBool>,
    writes: Arc<std::sync::atomic::AtomicUsize>,
}

struct FailingCommitWriter {
    inner: <SharedStore<RedbStore> as Store>::Writer,
    failed: Arc<std::sync::atomic::AtomicBool>,
}

impl Store for FailingCommitStore {
    type Reader = <SharedStore<RedbStore> as Store>::Reader;
    type Writer = FailingCommitWriter;

    fn open(path: &std::path::Path) -> Result<Self, precision_store::OpenError> {
        Ok(Self {
            inner: SharedStore::open(path)?,
            failed: Arc::default(),
            writes: Arc::default(),
        })
    }

    fn read(&self) -> Result<Self::Reader, precision_store::StoreError> {
        self.inner.read()
    }

    fn write(&self) -> Result<Self::Writer, precision_store::StoreError> {
        self.writes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.failed.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(precision_store::StoreError::ReopenRequired);
        }
        Ok(FailingCommitWriter {
            inner: self.inner.write()?,
            failed: Arc::clone(&self.failed),
        })
    }
}

impl precision_store::StoreRead for FailingCommitWriter {
    fn visit_table_metadata(
        &self,
        visitor: &mut precision_store::TableMetadataVisitor<'_>,
    ) -> Result<precision_store::VisitOutcome, precision_store::StoreError> {
        self.inner.visit_table_metadata(visitor)
    }

    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<precision_store::VisitOutcome, precision_store::StoreError> {
        self.inner.visit(table, key, visitor)
    }

    fn visit_range(
        &self,
        table: TableName<'_>,
        start: std::ops::Bound<&[u8]>,
        end: std::ops::Bound<&[u8]>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<precision_store::VisitOutcome, precision_store::StoreError> {
        self.inner.visit_range(table, start, end, visitor)
    }

    fn visit_last(
        &self,
        table: TableName<'_>,
        visitor: &mut precision_store::EntryVisitor<'_>,
    ) -> Result<precision_store::VisitOutcome, precision_store::StoreError> {
        self.inner.visit_last(table, visitor)
    }

    fn get(
        &self,
        table: TableName<'_>,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>, precision_store::StoreError> {
        self.inner.get(table, key)
    }

    fn scan_from(
        &self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<precision_store::KeyValue>, precision_store::StoreError> {
        self.inner.scan_from(table, start, limit)
    }

    fn scan_range(
        &self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<precision_store::KeyValue>, precision_store::StoreError> {
        self.inner.scan_range(table, start, end, limit)
    }

    fn last(
        &self,
        table: TableName<'_>,
    ) -> Result<Option<precision_store::KeyValue>, precision_store::StoreError> {
        self.inner.last(table)
    }

    fn inspect_table(
        &self,
        table: TableName<'_>,
    ) -> Result<precision_store::TableInspection, precision_store::StoreError> {
        self.inner.inspect_table(table)
    }
}

impl StoreWriter for FailingCommitWriter {
    fn put(
        &mut self,
        table: TableName<'_>,
        key: &[u8],
        value: &[u8],
    ) -> Result<(), precision_store::StoreError> {
        self.inner.put(table, key, value)
    }

    fn delete(
        &mut self,
        table: TableName<'_>,
        key: &[u8],
    ) -> Result<(), precision_store::StoreError> {
        self.inner.delete(table, key)
    }

    fn drop_table(&mut self, table: TableName<'_>) -> Result<(), precision_store::StoreError> {
        self.inner.drop_table(table)
    }

    fn reserve<E: std::error::Error + 'static>(
        &mut self,
        table: TableName<'_>,
        key: &[u8],
        length: usize,
        emit: impl FnOnce(
            &mut precision_store::ReservedFill<'_>,
        ) -> Result<std::ops::ControlFlow<()>, E>,
    ) -> Result<std::ops::ControlFlow<()>, precision_store::ReserveError<E>> {
        self.inner.reserve(table, key, length, emit)
    }

    fn commit(self) -> Result<(), precision_store::CommitError> {
        drop(self.inner);
        self.failed.store(true, std::sync::atomic::Ordering::SeqCst);
        Err(precision_store::CommitError::new(
            precision_store::BackendError::new(std::io::Error::other("the disk went away")),
        ))
    }
}

/// The typed refusal an error carries as its detail, decoded from the base64 protobuf the wire holds.
fn decoded_refusal(
    error: &connectrpc::ConnectError,
) -> precision_contract::precision::store::v1::StoreLayoutRefusal {
    use buffa::Message as _;
    let detail = error
        .details
        .iter()
        .find(|detail| detail.type_url == "precision.store.v1.StoreLayoutRefusal")
        .expect("the answer carries the typed refusal");
    let text = detail.value.as_deref().expect("the detail holds its value");
    let mut bytes = Vec::new();
    let (mut accumulated, mut bits) = (0_u32, 0_u32);
    for symbol in text.trim_end_matches('=').bytes() {
        let value = match symbol {
            b'A'..=b'Z' => symbol - b'A',
            b'a'..=b'z' => symbol - b'a' + 26,
            b'0'..=b'9' => symbol - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            other => panic!("not base64: {other}"),
        };
        accumulated = (accumulated << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push(u8::try_from((accumulated >> bits) & 0xff).unwrap());
        }
    }
    precision_contract::precision::store::v1::StoreLayoutRefusal::decode_from_slice(&bytes)
        .expect("the detail is the refusal")
}

#[tokio::test]
async fn a_lift_whose_commit_failed_answers_a_typed_reopen_remedy_and_not_the_lift() {
    let directory = refused_directory();
    let refused = refused_store::<FailingCommitStore>(&directory);
    let writes = Arc::clone(&refused.store().writes);
    let (api, signal) = MaintenanceApi::new(refused, &OperationRegistry::embedded().unwrap());
    let transport = LocalTransport::in_process(api.service());
    let who = human("cli", "alice");

    let failed = lifecycle(&transport, &who)
        .lift_store_layout(LiftStoreLayoutRequest::default())
        .await
        .unwrap_err();

    assert_eq!(
        failed.code,
        ErrorCode::FailedPrecondition,
        "the lift itself answers the refusal and not an internal error: {failed:?}"
    );
    let detail = decoded_refusal(&failed);
    assert_eq!(detail.kind, "store-reopen-required", "{detail:?}");
    assert!(
        detail.remedy.contains("restart"),
        "the typed refusal of the first answer names the restart: {detail:?}"
    );
    assert!(
        failed
            .message
            .as_deref()
            .is_some_and(|message| message.contains("restart")),
        "the first answer names the remedy: {failed:?}"
    );
    let admission = lifecycle(&transport, &who)
        .get_store_admission(GetStoreAdmissionRequest::default())
        .await
        .unwrap()
        .into_owned();
    let Some(Admission::Refused(refusal)) = admission.admission else {
        panic!("the store is still not admitted: {admission:?}");
    };
    assert_eq!(refusal.kind, "store-reopen-required");
    assert!(
        refusal.remedy.contains("restart")
            && !refusal.remedy.contains("run `precision lift-store-layout`"),
        "the remedy is the reopen and never the lift that cannot run: {refusal:?}"
    );
    let project = ProjectServiceClient::new(transport.clone(), Harness::anonymous_config())
        .get_status(GetStatusRequest::default())
        .await
        .unwrap_err();
    assert_eq!(project.code, ErrorCode::FailedPrecondition);
    assert!(
        project
            .message
            .as_deref()
            .is_some_and(|message| message.contains("restart")),
        "{project:?}"
    );
    let attempts = writes.load(std::sync::atomic::Ordering::SeqCst);
    let again = lifecycle(&transport, &who)
        .lift_store_layout(LiftStoreLayoutRequest::default())
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::FailedPrecondition);
    assert_eq!(
        writes.load(std::sync::atomic::Ordering::SeqCst),
        attempts,
        "a store that needs reopening is not asked to write again"
    );
    drop(signal);
}

/// A store that counts the write transactions opened on it.
#[derive(Clone)]
struct CountingStore {
    inner: SharedStore<RedbStore>,
    writes: Arc<std::sync::atomic::AtomicUsize>,
}

impl Store for CountingStore {
    type Reader = <SharedStore<RedbStore> as Store>::Reader;
    type Writer = <SharedStore<RedbStore> as Store>::Writer;

    fn open(path: &std::path::Path) -> Result<Self, precision_store::OpenError> {
        Ok(Self {
            inner: SharedStore::open(path)?,
            writes: Arc::default(),
        })
    }

    fn read(&self) -> Result<Self::Reader, precision_store::StoreError> {
        self.inner.read()
    }

    fn write(&self) -> Result<Self::Writer, precision_store::StoreError> {
        self.writes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.write()
    }
}

#[tokio::test]
async fn the_refusal_is_decided_when_the_store_is_held_and_no_request_recomputes_it() {
    let directory = refused_directory();
    let refused = refused_store::<CountingStore>(&directory);
    let writes = Arc::clone(&refused.store().writes);
    let held = writes.load(std::sync::atomic::Ordering::SeqCst);
    let (api, _signal) = MaintenanceApi::new(refused, &OperationRegistry::embedded().unwrap());
    let transport = LocalTransport::in_process(api.service());
    let who = human("cli", "alice");

    for _ in 0..3 {
        let admission = lifecycle(&transport, &who)
            .get_store_admission(GetStoreAdmissionRequest::default())
            .await
            .unwrap()
            .into_owned();
        assert!(matches!(admission.admission, Some(Admission::Refused(_))));
        let refused = ProjectServiceClient::new(transport.clone(), Harness::anonymous_config())
            .get_status(GetStatusRequest::default())
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::FailedPrecondition);
    }

    assert_eq!(
        writes.load(std::sync::atomic::Ordering::SeqCst),
        held,
        "six requests opened no write transaction"
    );
}
