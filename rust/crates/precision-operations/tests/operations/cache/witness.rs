//! The cached native report is keyed by the witness of the `NoReturn` facts its analysis consumed.

use super::support::{counting_parts, open, published_witness};
use crate::support::{Workspace, human};
use precision_binary_model::{FileOffset, InputIdentity, StageAddress};
use precision_claims::{
    Element, FactKind, FactValue, OverrideTarget, ReturnBehavior, SourceActivation, SourceClass,
    SourceSelector,
};
use precision_fixtures::import_thunk_image;
use precision_journal::CacheWriteOutcome;
use precision_operations::StaticCacheOutcome;
use precision_resource_bounds::ResourceBounds;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const THUNK_TARGET_OFFSET: u64 = 0x210;

fn thunk_target(input: InputIdentity) -> Element {
    Element::new(
        input,
        StageAddress::FileImage(FileOffset::new(THUNK_TARGET_OFFSET)),
    )
}

fn write_thunk(workspace: &Workspace) -> (std::path::PathBuf, InputIdentity) {
    let bytes = import_thunk_image();
    let path = workspace.root().join("witness-thunk.exe");
    std::fs::write(&path, &bytes).unwrap();
    (path, InputIdentity::of_content(&bytes))
}

#[test]
fn a_canonical_rename_keeps_the_cached_report_under_its_witness() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let (path, input) = write_thunk(&workspace);
    let who = human("cache-test", "alice");
    operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let first = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    let StaticCacheOutcome::Published {
        witness,
        outcome: CacheWriteOutcome::Stored,
    } = first.cache()
    else {
        panic!(
            "the first analysis must publish its report: {:?}",
            first.cache()
        );
    };
    let witness = *witness;
    let first_bytes = precision_project_format::encode_record(first.report()).unwrap();
    let decoded = calls.load(Ordering::SeqCst);
    assert!(decoded > 0);
    operations
        .rename_function(thunk_target(input), "renamed_thunk", &who)
        .unwrap()
        .continue_value()
        .expect("rename must complete");
    let hit = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(
        matches!(hit.cache(), StaticCacheOutcome::Hit { witness: reused } if *reused == witness),
        "a rename changes no NoReturn fact, so the report is reused: {:?}",
        hit.cache()
    );
    assert_eq!(
        precision_project_format::encode_record(hit.report()).unwrap(),
        first_bytes
    );
    assert_eq!(calls.load(Ordering::SeqCst), decoded);
}

#[test]
fn a_decided_no_return_fact_changes_the_witness_and_replaces_the_cached_report() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let (path, input) = write_thunk(&workspace);
    let who = human("cache-test", "alice");
    operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let first = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    let StaticCacheOutcome::Published {
        witness: original, ..
    } = first.cache()
    else {
        panic!(
            "the first analysis must publish its report: {:?}",
            first.cache()
        );
    };
    let original = *original;
    let original_bytes = precision_project_format::encode_record(first.report()).unwrap();
    let decision = operations
        .decide_fact(
            thunk_target(input),
            FactValue::NoReturn {
                behavior: ReturnBehavior::DoesNotReturn,
            },
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("fact decision must complete");
    let stopped = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    let StaticCacheOutcome::Published {
        witness: changed,
        outcome: CacheWriteOutcome::Stored,
    } = stopped.cache()
    else {
        panic!(
            "a changed NoReturn set must not reuse the report: {:?}",
            stopped.cache()
        );
    };
    assert_ne!(*changed, original);
    assert_ne!(
        precision_project_format::encode_record(stopped.report()).unwrap(),
        original_bytes
    );
    operations
        .undo(Some(decision.sequence()), &who)
        .unwrap()
        .continue_value()
        .expect("undo must complete");
    let restored = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(
        matches!(
            restored.cache(),
            StaticCacheOutcome::Published {
                witness,
                outcome: CacheWriteOutcome::Stored,
            } if *witness == original
        ),
        "the identity holds one row, so the restored set is stored again: {:?}",
        restored.cache()
    );
    assert_eq!(
        precision_project_format::encode_record(restored.report()).unwrap(),
        original_bytes
    );
}

#[test]
fn disabling_the_only_no_return_support_restores_the_original_witness() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let (path, input) = write_thunk(&workspace);
    let who = human("cache-test", "alice");
    operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let first = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    let StaticCacheOutcome::Published {
        witness: original,
        outcome: CacheWriteOutcome::Stored,
    } = first.cache()
    else {
        panic!(
            "the first analysis must publish its report: {:?}",
            first.cache()
        );
    };
    let original = *original;
    let original_bytes = precision_project_format::encode_record(first.report()).unwrap();
    operations
        .decide_fact(
            thunk_target(input),
            FactValue::NoReturn {
                behavior: ReturnBehavior::DoesNotReturn,
            },
            &who,
        )
        .unwrap()
        .continue_value()
        .expect("fact decision must complete");
    let stopped = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(matches!(
        stopped.cache(),
        StaticCacheOutcome::Published { .. }
    ));
    let selector = SourceSelector::builder()
        .source(SourceClass::HumanDecision)
        .target(OverrideTarget::Kind {
            kind: FactKind::NoReturn,
        })
        .build();
    operations
        .set_source_activation(selector, SourceActivation::Disabled, &who)
        .unwrap()
        .continue_value()
        .expect("source activation must complete");
    let restored = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(
        matches!(
            restored.cache(),
            StaticCacheOutcome::Published {
                witness,
                outcome: CacheWriteOutcome::Stored,
            } if *witness == original
        ),
        "the disabled support restores the original NoReturn set: {:?}",
        restored.cache()
    );
    assert_eq!(
        precision_project_format::encode_record(restored.report()).unwrap(),
        original_bytes
    );
}

#[test]
fn a_policy_on_another_kind_and_an_unrelated_input_keep_the_cached_report() {
    let workspace = Workspace::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let operations = open(
        &workspace,
        counting_parts(&calls),
        ResourceBounds::default(),
    );
    let (path, input) = write_thunk(&workspace);
    let who = human("cache-test", "alice");
    operations
        .load_input(&path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let first = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    let original = published_witness(first.cache());
    let selector = SourceSelector::builder()
        .source(SourceClass::HumanDecision)
        .target(OverrideTarget::Kind {
            kind: FactKind::Name,
        })
        .build();
    operations
        .set_source_activation(selector, SourceActivation::Disabled, &who)
        .unwrap()
        .continue_value()
        .expect("source activation must complete");
    let (other_path, _) = workspace.write_image("unrelated.exe");
    operations
        .load_input(&other_path, &who)
        .unwrap()
        .continue_value()
        .expect("input loading must complete");
    let hit = operations
        .analyze_static_cached(input, &[], 4)
        .unwrap()
        .continue_value()
        .expect("cached analysis must complete");
    assert!(
        matches!(hit.cache(), StaticCacheOutcome::Hit { witness } if *witness == original),
        "a policy on another kind and an unrelated input change no NoReturn fact: {:?}",
        hit.cache()
    );
}
