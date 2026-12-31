mod analysis_semantics_gate;
mod analysis_semantics_version;
mod cancellation;
mod codec_stack;
mod coordinator;
mod declaration_metadata;
mod drift_double;
mod large_fixture;
mod large_review;
mod listing_identity;
mod listing_pages;
mod metadata_admission;
mod multi_conflict_refusal;
mod native_claim_dependencies;
mod pages_deadline;
mod panicking_attestation_decoder;
mod pass_memory_pages;
mod realisation_change;
mod recipe_admission;
mod reconstruction;
mod record_size_reads;
mod retained_claims;
mod retained_migration;
mod retention_hold;
mod review_provenance;
mod selection;
mod selection_pages;
mod status_record_bound;
mod store_fixture_export;
mod support;
mod timed_decoder;

use super::support::{counting_parts, open, open_with_clock, parts, published_witness};
use crate::support::{Workspace, human};
use precision_claims::SourceClass;
use precision_fixtures::CountingIcedDecoder;
use precision_journal::PublicationOutcome;
use precision_operations::{NativeProducerError, OperationError, ProviderRole, StaticCacheOutcome};
use precision_reproducibility::{ProviderReproducibility, UncachedReason};
use precision_resource_bounds::ResourceBounds;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scenario walked step by step, its order being what it checks"
)]
fn accepted_native_scope_is_unselected_and_repeated_hits_execute_fresh_qualification() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let bytes = precision_fixtures::import_thunk_image();
    let path = workspace.root().join("qualified-references.exe");
    std::fs::write(&path, &bytes).unwrap();
    let input = operations
        .load_input(&path, &human("native-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete")
        .image()
        .identity();
    let journal = operations.project().journal();
    let before = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let events = journal.subscribe();
    let manifest = operations.project().manifest().unwrap().to_bytes().unwrap();
    let first = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    assert_eq!(first.read_revision, before.revision());
    assert!(matches!(
        first.publication,
        PublicationOutcome::Stored { .. }
    ));
    // The complete read: the namespace claims are compared below.
    let after = journal
        .complete_analysis_status_for_tests()
        .unwrap()
        .continue_value()
        .expect("analysis status must complete")
        .arbitration;
    assert_eq!(before.sequence(), after.sequence());
    assert_eq!(before.entities(), after.entities());
    assert_eq!(
        operations.project().manifest().unwrap().to_bytes().unwrap(),
        manifest
    );
    assert_eq!(after.manifest().selected_analysis(), []);
    assert_eq!(after.current_claims(), [] as [precision_claims::Claim; 0]);
    let namespace = &after.complete_catalog_for_tests().namespaces[&first.namespace];
    assert_ne!(
        namespace.claims().unwrap_or_default(),
        [] as [precision_claims::Claim; 0]
    );
    assert!(
        namespace
            .claims()
            .unwrap_or_default()
            .iter()
            .all(|claim| claim.content().source() == SourceClass::BinaryDerivedProof)
    );
    let witness = published_witness(first.analysis.cache());
    assert!(
        journal
            .cached_result(&before.cache_key(namespace.recipe().identity.clone(), witness))
            .unwrap()
            .continue_value()
            .expect("cache read must complete")
            .is_some(),
        "a report published under its witness stays eligible across the derived publication"
    );
    assert!(matches!(
        events.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    let second = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    assert!(matches!(
        second.publication,
        PublicationOutcome::Unchanged { .. }
    ));
    let decoded = calls.load(Ordering::SeqCst);
    let third = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    assert!(matches!(
        third.analysis.cache(),
        StaticCacheOutcome::Hit { .. }
    ));
    assert!(matches!(
        third.publication,
        PublicationOutcome::Unchanged { .. }
    ));
    assert!(calls.load(Ordering::SeqCst) > decoded);
    assert_eq!(third.namespace, first.namespace);
    assert_eq!(
        precision_project_format::encode_record(third.analysis.report()).unwrap(),
        precision_project_format::encode_record(first.analysis.report()).unwrap()
    );
    let revision = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    drop(operations);
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let restart = operations
        .produce_native(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("native production must complete");
    assert!(matches!(
        restart.analysis.cache(),
        StaticCacheOutcome::Hit { .. }
    ));
    assert!(matches!(
        restart.publication,
        PublicationOutcome::Unchanged { .. }
    ));
    assert_eq!(restart.read_revision, revision);
}

#[test]
fn an_unattested_used_decoder_cannot_publish_a_native_scope() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let decoder = CountingIcedDecoder::builder()
        .calls(calls)
        .reproducibility(ProviderReproducibility::Uncached(
            UncachedReason::MutableConfiguration,
        ))
        .build();
    let operations = open(
        &workspace,
        parts(Arc::new(decoder)),
        ResourceBounds::default(),
    );
    let (path, input) = workspace.write_image("unattested-native.exe");
    operations
        .load_input(&path, &human("native-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    let failure = operations.produce_native(input, &[], 4).unwrap_err();
    assert!(
        matches!(failure, OperationError::NativeProducer(NativeProducerError::Attestation(ref source))
        if source.provider == ProviderRole::PrimaryDecoder && source.cause == UncachedReason::MutableConfiguration),
        "{failure:?}",
    );
    let after = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(after.revision(), before);
    assert!(after.complete_catalog_for_tests().namespaces.is_empty());
    assert!(matches!(
        operations
            .analyze_static_cached(input, &[], 4)
            .unwrap()
            .continue_value()
            .expect("static analysis must complete")
            .cache(),
        StaticCacheOutcome::Uncached {
            provider: ProviderRole::PrimaryDecoder,
            cause: UncachedReason::MutableConfiguration
        }
    ));
}

#[test]
fn late_native_qualification_on_a_report_hit_has_no_namespace_publication() {
    use precision_clock::{Clock, ManualClock};
    use precision_pass_host::PassFailureKind;
    use std::{sync::atomic::AtomicBool, time::Duration};
    let workspace = Workspace::new();
    let delayed = Arc::new(AtomicBool::new(false));
    let clock = Arc::new(ManualClock::new());
    let decoder = timed_decoder::TimedDecoder::builder()
        .delayed(Arc::clone(&delayed))
        .delay(Duration::from_millis(600))
        .clock(Arc::clone(&clock))
        .build();
    let bounds = ResourceBounds::builder().pass_time_budget_ms(500).build();
    let operations = open_with_clock(
        &workspace,
        parts(Arc::new(decoder)),
        bounds,
        Arc::clone(&clock) as Arc<dyn Clock>,
    );
    let (path, input) = workspace.write_image("late-native.exe");
    operations
        .load_input(&path, &human("native-test", "alice"))
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let report = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("static analysis must complete");
    assert!(matches!(
        report.cache(),
        StaticCacheOutcome::Published { .. }
    ));
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete")
        .revision();
    delayed.store(true, Ordering::SeqCst);
    let failure = operations.produce_native(input, &[], 4).unwrap_err();
    let OperationError::Pass(failure) = failure else {
        panic!("expected actual hosted qualification refusal")
    };
    assert!(
        matches!(failure.kind(), PassFailureKind::BudgetExceeded { .. }),
        "actual failure: {failure:?}"
    );
    let after = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(after.revision(), before);
    assert!(after.complete_catalog_for_tests().namespaces.is_empty());
    drop(operations);
    assert_eq!(super::support::rows(&workspace).len(), 1);
}
