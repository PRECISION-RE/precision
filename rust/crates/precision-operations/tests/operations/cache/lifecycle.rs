use super::support::{counting_parts, descriptor, open, open_with_clock, parts, rows, store_path};
use crate::support::{Workspace, human};
use precision_binary_model::VirtualAddress;
use precision_clock::{Clock, ManualClock};
use precision_decoder::{DecodeError, DecodedInstruction, Decoder};
use precision_operations::{OperationError, StaticCacheError, StaticCacheOutcome};
use precision_pass_host::{PassFailureKind, PassStop};
use precision_reproducibility::ProviderReproducibility;
use precision_resource_bounds::ResourceBounds;
use precision_store::{Store, StoreWriter};
use precision_store_redb::RedbStore;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Debug)]
struct ClearFailureDecoder(std::path::PathBuf);

impl Decoder for ClearFailureDecoder {
    fn name(&self) -> &'static str {
        "iced-x86"
    }
    fn reproducibility(&self) -> ProviderReproducibility {
        ProviderReproducibility::Attested(descriptor("trusted-complete-test-decoder-clear-failure"))
    }
    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        if self.0.is_file() {
            std::fs::remove_file(&self.0).unwrap();
            std::fs::create_dir(&self.0).unwrap();
        }
        precision_decoder_iced_x86::IcedDecoder.decode(bytes, address)
    }
}

#[test]
fn a_successful_preparation_refused_by_record_cleanup_cannot_publish() {
    let workspace = Workspace::new();
    let record = workspace
        .root()
        .join(precision_project::constants::LOCAL_STATE_DIRECTORY)
        .join(precision_operations::constants::IN_FLIGHT_FILE_NAME);
    let operations = open(
        &workspace,
        parts(Arc::new(ClearFailureDecoder(record))),
        ResourceBounds::default(),
    );
    let (path, input) = workspace.write_image("clear-failure.exe");
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let error = operations.analyze_static_cached(input, &[], 4).unwrap_err();
    let OperationError::Pass(failure) = error else {
        panic!("expected hosted cleanup refusal")
    };
    assert!(matches!(failure.kind(), PassFailureKind::InFlightRecord(_)));
    assert_eq!(
        operations
            .project()
            .journal()
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .sequence(),
        before.sequence()
    );
    drop(operations);
    assert_eq!(rows(&workspace), Vec::new());
}

const NONCOOPERATIVE_PASS_BUDGET_MS: u64 = 500;
const NONCOOPERATIVE_DECODER_DELAY_MS: u64 = 600;

#[derive(Debug, bon::Builder)]
struct SlowDecoder {
    calls: Arc<AtomicUsize>,
    clock: Arc<ManualClock>,
}

impl Decoder for SlowDecoder {
    fn name(&self) -> &'static str {
        "iced-x86"
    }
    fn reproducibility(&self) -> ProviderReproducibility {
        ProviderReproducibility::Attested(descriptor("trusted-complete-test-decoder-slow"))
    }
    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.clock.advance(std::time::Duration::from_millis(
            NONCOOPERATIVE_DECODER_DELAY_MS,
        ));
        precision_decoder_iced_x86::IcedDecoder.decode(bytes, address)
    }
}

#[test]
fn a_noncooperative_decoder_cannot_publish_after_the_deadline() {
    let workspace = Workspace::new();
    let bounds = ResourceBounds::builder()
        .pass_time_budget_ms(NONCOOPERATIVE_PASS_BUDGET_MS)
        .build();
    let calls = Arc::new(AtomicUsize::new(0));
    let clock = Arc::new(ManualClock::new());
    let decoder = SlowDecoder::builder()
        .calls(Arc::clone(&calls))
        .clock(Arc::clone(&clock))
        .build();
    let operations = open_with_clock(
        &workspace,
        parts(Arc::new(decoder)),
        bounds,
        Arc::clone(&clock) as Arc<dyn Clock>,
    );
    let (path, input) = workspace.write_image("deadline.exe");
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let error = operations.analyze_static_cached(input, &[], 4).unwrap_err();
    assert_ne!(calls.load(Ordering::SeqCst), 0);
    assert!(
        matches!(error, OperationError::Pass(ref failure) if matches!(failure.kind(), PassFailureKind::BudgetExceeded { .. }))
    );
    drop(operations);
    assert_eq!(rows(&workspace), Vec::new());
}

#[test]
fn malformed_and_noncanonical_native_bytes_are_failures_without_reexecution() {
    for certified in [false, true] {
        for corrupt_shape in [Some(b"{}".as_slice()), Some(b"{".as_slice()), None] {
            refuse_cached_bytes(corrupt_shape, certified);
        }
    }
}

fn replace_bytes_without_stamp(workspace: &Workspace, key: &[u8], payload: &[u8]) {
    let store = RedbStore::open(&store_path(workspace)).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .put(
            precision_journal::constants::CACHE_RESULTS_TABLE,
            key,
            payload,
        )
        .unwrap();
    writer.commit().unwrap();
}

fn refuse_cached_bytes(corrupt_shape: Option<&[u8]>, certified: bool) {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let (path, input) = workspace.write_image("corrupt.exe");
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    let view = operations
        .query_view(
            precision_operations::ReportParameters::builder()
                .input(input)
                .additional_entries(&[])
                .minimum_string_characters(4)
                .build(),
        )
        .unwrap()
        .continue_value()
        .unwrap();
    let key = view.report().stored().identity.key().clone();
    drop(view);
    drop(operations);
    let row = rows(&workspace).pop().unwrap();
    let payload = if let Some(bytes) = corrupt_shape {
        bytes.to_vec()
    } else {
        let report: precision_static_analysis::StaticAnalysis =
            precision_project_format::decode_record(row.value()).unwrap();
        serde_json::to_vec_pretty(&report).unwrap()
    };
    if certified {
        // A writer can attest to bytes which still fail the canonical or report check.
        let operations = open(
            &workspace,
            counting_parts(&calls),
            ResourceBounds::default(),
        );
        assert!(
            operations
                .project()
                .journal()
                .cache_result(&key, &payload)
                .unwrap()
                .is_continue()
        );
    } else {
        replace_bytes_without_stamp(&workspace, row.key(), &payload);
    }
    let decoded = calls.load(Ordering::SeqCst);
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let error = operations.analyze_static_cached(input, &[], 4).unwrap_err();
    let OperationError::Pass(failure) = error else {
        panic!("expected hosted payload refusal")
    };
    let PassFailureKind::Stopped(PassStop::Failed(source)) = failure.kind() else {
        panic!("expected native typed cache refusal")
    };
    let failure = source.downcast_ref::<StaticCacheError>().unwrap();
    if certified {
        let StaticCacheError::StoredPayload {
            source, content, ..
        } = failure
        else {
            panic!("expected failed record validation: {failure:?}")
        };
        assert_eq!(
            *content,
            precision_binary_model::InputIdentity::of_content(&payload)
        );
        if corrupt_shape.is_none() {
            assert!(matches!(
                source,
                precision_project_format::RecordError::NotCanonical
            ));
        }
    } else {
        assert!(matches!(failure,
            StaticCacheError::Journal(precision_journal::JournalError::Cache(
                precision_journal::CacheError::ContentMismatch{content, ..}
            )) if *content==precision_binary_model::InputIdentity::of_content(&payload)
        ));
    }
    assert_eq!(calls.load(Ordering::SeqCst), decoded);
}

#[test]
fn a_lost_payload_recomputes_without_changing_the_canonical_sequence_or_claims() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let (path, input) = workspace.write_image("lost.exe");
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let fresh = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    let original = precision_project_format::encode_record(fresh.report()).unwrap();
    let snapshot = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    drop(operations);
    let row = rows(&workspace).pop().unwrap();
    let store = RedbStore::open(&store_path(&workspace)).unwrap();
    let mut writer = store.write().unwrap();
    writer
        .delete(precision_journal::constants::CACHE_RESULTS_TABLE, row.key())
        .unwrap();
    writer.commit().unwrap();
    drop(store);
    let decoded = calls.load(Ordering::SeqCst);
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let restored = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(matches!(
        restored.cache(),
        StaticCacheOutcome::Published { .. }
    ));
    assert!(calls.load(Ordering::SeqCst) > decoded);
    assert_eq!(
        precision_project_format::encode_record(restored.report()).unwrap(),
        original
    );
    let after = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(after.sequence(), snapshot.sequence());
    assert_eq!(after.entities(), snapshot.entities());
}

#[derive(Debug, bon::Builder)]
struct PausedDecoder {
    ready: std::sync::mpsc::Sender<()>,
    resume: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    #[builder(default)]
    calls: AtomicUsize,
}

impl Decoder for PausedDecoder {
    fn name(&self) -> &'static str {
        "iced-x86"
    }
    fn reproducibility(&self) -> ProviderReproducibility {
        ProviderReproducibility::Attested(descriptor("trusted-complete-test-decoder-paused"))
    }
    fn decode(
        &self,
        bytes: &[u8],
        address: VirtualAddress,
    ) -> Result<DecodedInstruction, DecodeError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            self.ready.send(()).unwrap();
            self.resume
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
        }
        precision_decoder_iced_x86::IcedDecoder.decode(bytes, address)
    }
}

fn paused_parts() -> (
    precision_operations::AnalysisParts,
    std::sync::mpsc::Receiver<()>,
    std::sync::mpsc::Sender<()>,
) {
    let (ready_send, ready_receive) = std::sync::mpsc::channel();
    let (resume_send, resume_receive) = std::sync::mpsc::channel();
    let decoder = PausedDecoder::builder()
        .ready(ready_send)
        .resume(std::sync::Mutex::new(resume_receive))
        .build();
    (parts(Arc::new(decoder)), ready_receive, resume_send)
}

#[test]
fn a_concurrent_edit_that_changes_no_analysis_input_publishes_the_report_without_retry() {
    let workspace = Workspace::new();
    let (providers, ready_receive, resume_send) = paused_parts();
    let operations = open(&workspace, providers, ResourceBounds::default());
    let (path, input) = workspace.write_image("concurrent.exe");
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let mut published_report = Vec::new();
    std::thread::scope(|scope| {
        let analysis = scope.spawn(|| operations.analyze_static_cached(input, &[], 4));
        ready_receive
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        operations
            .rename_function(
                crate::support::element(input, crate::support::code_address()),
                "retained_human_name",
                &human("cache-test", "alice"),
            )
            .unwrap()
            .continue_value()
            .expect("rename must complete");
        let current = operations
            .project()
            .journal()
            .arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot must complete")
            .sequence();
        assert_ne!(current, before.sequence());
        resume_send.send(()).unwrap();
        let result = analysis
            .join()
            .unwrap()
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        assert!(matches!(
            result.cache(),
            StaticCacheOutcome::Published {
                outcome: precision_journal::CacheWriteOutcome::Stored,
                ..
            }
        ));
        assert_ne!(result.report().functions, Vec::new());
        published_report = precision_project_format::encode_record(result.report()).unwrap();
    });
    let after = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(
        after
            .entities()
            .iter()
            .flat_map(precision_project_format::EntityFile::claims)
            .count(),
        1
    );
    drop(operations);
    let stored = rows(&workspace);
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].value(), published_report.as_slice());
}

#[test]
fn concurrent_identical_preparations_report_stored_and_unchanged_without_canonical_events() {
    let workspace = Workspace::new();
    let (providers, ready_receive, resume_send) = paused_parts();
    let operations = open(&workspace, providers, ResourceBounds::default());
    let (path, input) = workspace.write_image("identical-concurrent.exe");
    operations
        .load_input(&path, &human("cache-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let snapshot = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let events = operations.project().journal().subscribe();
    std::thread::scope(|scope| {
        let first = scope.spawn(|| operations.analyze_static_cached(input, &[], 4));
        ready_receive
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        let second = operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        assert!(matches!(
            second.cache(),
            StaticCacheOutcome::Published {
                outcome: precision_journal::CacheWriteOutcome::Stored,
                ..
            }
        ));
        let record_path = workspace
            .root()
            .join(precision_project::constants::LOCAL_STATE_DIRECTORY)
            .join(precision_operations::constants::IN_FLIGHT_FILE_NAME);
        let recorded: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&record_path).unwrap()).unwrap();
        assert_eq!(
            recorded,
            serde_json::json!([{
                "origin": precision_pass_host::PassOrigin::BuiltIn.name(),
                "name": precision_static_analysis::RECURSIVE_ANALYSIS_PASS_NAME,
                "count": "1",
            }])
        );
        resume_send.send(()).unwrap();
        let first = first
            .join()
            .unwrap()
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        assert!(matches!(
            first.cache(),
            StaticCacheOutcome::Published {
                outcome: precision_journal::CacheWriteOutcome::Unchanged,
                ..
            }
        ));
        assert_eq!(
            precision_project_format::encode_record(first.report()).unwrap(),
            precision_project_format::encode_record(second.report()).unwrap()
        );
        assert!(!record_path.exists());
    });
    let after = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(snapshot.sequence(), after.sequence());
    assert_eq!(snapshot.entities(), after.entities());
    assert!(matches!(
        events.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    drop(operations);
    assert_eq!(rows(&workspace).len(), 1);
}
