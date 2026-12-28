use super::support::{counting_parts, open, published_witness, rows};
use crate::support::{Workspace, human};
use precision_journal::CacheWriteOutcome;
use precision_operations::StaticCacheOutcome;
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
fn real_fresh_hit_and_restart_preserve_complete_native_report_without_decoder_execution() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let (path, input) = workspace.write_image("cached.exe");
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
        .rename_function(
            crate::support::element(input, crate::support::code_address()),
            "human_function",
            &human("cache-test", "alice"),
        )
        .unwrap()
        .continue_value()
        .expect("rename must complete");
    operations.checkpoint().unwrap().into_recorded().pop();
    let status = operations.status().unwrap();
    let events = operations.project().journal().subscribe();
    let before = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let manifest_bytes = operations.project().manifest().unwrap().to_bytes().unwrap();
    let entity_bytes: Vec<_> = before
        .entities()
        .iter()
        .map(|entity| entity.to_bytes().unwrap())
        .collect();
    let fresh = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(matches!(
        fresh.cache(),
        StaticCacheOutcome::Published {
            outcome: CacheWriteOutcome::Stored,
            ..
        }
    ));
    let fresh_witness = published_witness(fresh.cache());
    let fresh_bytes = precision_project_format::encode_record(fresh.report()).unwrap();
    let decoded = calls.load(Ordering::SeqCst);
    assert!(decoded > 0);
    let hit = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(
        matches!(hit.cache(), StaticCacheOutcome::Hit { witness } if *witness == fresh_witness)
    );
    assert_eq!(
        precision_project_format::encode_record(hit.report()).unwrap(),
        fresh_bytes
    );
    assert_eq!(calls.load(Ordering::SeqCst), decoded);
    let after = operations
        .project()
        .journal()
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    assert_eq!(before.sequence(), after.sequence());
    assert_eq!(before.entities(), after.entities());
    assert_eq!(
        operations.project().manifest().unwrap().to_bytes().unwrap(),
        manifest_bytes
    );
    assert_eq!(
        after
            .entities()
            .iter()
            .map(|entity| entity.to_bytes().unwrap())
            .collect::<Vec<_>>(),
        entity_bytes
    );
    assert_eq!(operations.status().unwrap(), status);
    assert!(
        operations
            .checkpoint()
            .unwrap()
            .into_recorded()
            .pop()
            .is_none()
    );
    assert!(matches!(
        events.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
    drop(operations);
    assert_eq!(rows(&workspace).len(), 1);
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let restart = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(matches!(restart.cache(), StaticCacheOutcome::Hit { .. }));
    assert_eq!(calls.load(Ordering::SeqCst), decoded);
    assert_eq!(
        precision_project_format::encode_record(restart.report()).unwrap(),
        fresh_bytes
    );
}

#[test]
fn every_native_fixture_is_equal_on_a_real_metadata_cache_hit() {
    for bytes in super::support::native_images() {
        let workspace = Workspace::new();
        let parts = precision_operations::AnalysisParts::builder()
            .loader(Arc::new(
                precision_loader_object::ObjectLoader::attested(super::support::artifact())
                    .unwrap(),
            ))
            .primary_decoder(Arc::new(
                precision_decoder_iced_x86::IcedDecoder::attested(super::support::artifact())
                    .unwrap(),
            ))
            .secondary_decoder(Arc::new(precision_decoder_yaxpeax_x86::YaxpeaxDecoder))
            .msvc_metadata(Arc::new(
                precision_msvc_pelite::PeliteMsvcMetadata::attested(super::support::artifact())
                    .unwrap(),
            ))
            .native_analysis_artifact(super::support::artifact())
            .build();
        let operations = open(&workspace, parts, ResourceBounds::default());
        let path = workspace.root().join("native-cache.exe");
        std::fs::write(&path, bytes).unwrap();
        let input = operations
            .load_input(&path, &human("cache-test", "alice"))
            .unwrap()
            .continue_value()
            .expect("input loading must complete")
            .image()
            .identity();
        let fresh = operations
            .analyze_static_cached(input, &[], 3)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        let hit = operations
            .analyze_static_cached(input, &[], 3)
            .unwrap()
            .continue_value()
            .expect("cached analysis must complete");
        assert!(matches!(hit.cache(), StaticCacheOutcome::Hit { .. }));
        assert_eq!(
            precision_project_format::encode_record(fresh.report()).unwrap(),
            precision_project_format::encode_record(hit.report()).unwrap()
        );
    }
}
