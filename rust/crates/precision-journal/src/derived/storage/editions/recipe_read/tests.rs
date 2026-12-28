use std::cell::Cell;
use std::ops::{Bound, ControlFlow};

use precision_project_format::encode_record;
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
use precision_store::{
    EntryVisitor, KeyValue, Store, StoreError, StoreRead, StoreWriter, TableInspection,
    TableMetadataVisitor, TableName, VisitOutcome,
};

use super::visit_observed_current_recipe;
use crate::derived::storage::editions::control::NamespaceControl;
use crate::derived::storage::editions::production::{NamespaceProduction, ProductionBindingError};
use crate::derived::storage::editions::tests::item_fixture::{
    ItemFixture, all_kinds_candidate, item_fixture, item_fixture_with_header,
};
use crate::{JournalError, NamespaceState};

fn mark_current(fixture: &ItemFixture) {
    let mut writer = fixture.store.write().unwrap();
    writer
        .put(
            fixture.tables.namespaces().unwrap(),
            fixture.source.namespace.identity().digest(),
            &encode_record(&NamespaceControl {
                observed: fixture.source.edition,
                confirmed: Some(fixture.source.edition),
                state: NamespaceState::Current,
            })
            .unwrap(),
        )
        .unwrap();
    writer.commit().unwrap();
}

#[test]
fn earlier_typed_stop_prevents_recipe_admission_and_callback() {
    let fixture = item_fixture();
    let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
    let context = crate::derived::tests::support::pass_context(&bounds);
    let memory = ScopedMemory::new(&context);
    let reader = fixture.store.read().unwrap();
    let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
        assert_eq!(capture.capture(), Ok(true));
        let visited = visit_observed_current_recipe(
            &reader,
            &fixture.tables,
            fixture.source.namespace,
            &memory,
            &mut |_| panic!("callback after the earlier stop"),
        )
        .unwrap();
        assert!(visited.is_break());
        assert_eq!(memory.retained_bytes(), 0);
        Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
    });
    assert!(
        matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
    );
}

#[test]
fn only_logically_current_observed_recipes_reach_the_original_account_consumer() {
    let fixture = item_fixture();
    let bounds = ResourceBounds::default();
    let context = crate::derived::tests::support::pass_context(&bounds);
    let memory = ScopedMemory::new(&context);
    let sibling = memory.reserve(32).unwrap();
    let expected = all_kinds_candidate().recipe;
    let mut visits = 0;
    let reader = fixture.store.read().unwrap();
    let pending = visit_observed_current_recipe(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        &memory,
        &mut |_| {
            visits += 1;
            Ok(std::ops::ControlFlow::Continue(()))
        },
    )
    .unwrap();
    assert!(pending.is_continue());
    assert_eq!(visits, 0);
    assert_eq!(memory.retained_bytes(), 32);
    drop(reader);

    mark_current(&fixture);
    let reader = fixture.store.read().unwrap();
    let current = visit_observed_current_recipe(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        &memory,
        &mut |source| {
            visits += 1;
            assert!(matches!(
                source.matches(&expected)?,
                std::ops::ControlFlow::Continue(true)
            ));
            assert_eq!(
                precision_project_format::encode_scoped(
                    source,
                    precision_project_format::EmissionMode::Record
                )
                .unwrap(),
                encode_record(&expected).unwrap(),
            );
            assert!(memory.retained_bytes() > 32);
            Ok(std::ops::ControlFlow::Continue(()))
        },
    )
    .unwrap();
    assert!(current.is_continue());
    assert_eq!(visits, 1);
    assert_eq!(memory.retained_bytes(), 32);
    let refused = visit_observed_current_recipe(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        &memory,
        &mut |_| {
            Err(JournalError::ResourceAdmission(
                ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget,
                    limit: 7,
                    attempted: 8,
                },
            ))
        },
    );
    assert!(matches!(
        refused,
        Err(JournalError::ResourceAdmission(
            ResourceBoundError::LimitReached {
                bound: ResourceBound::PassTimeBudget,
                limit: 7,
                attempted: 8,
            }
        ))
    ));
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn current_recipe_comparison_keeps_large_stored_metadata_borrowed() {
    let header = crate::derived::tests::support::stored_header_with_frozen_inputs(3_000);
    let expected = header.recipe.clone();
    let fixture = item_fixture_with_header(&header);
    mark_current(&fixture);
    let bounds = ResourceBounds::builder().pass_memory_bytes(24_576).build();
    assert!(
        encode_record(&expected).unwrap().len() as u64 > bounds.limit(ResourceBound::PassMemory)
    );
    let context = crate::derived::tests::support::pass_context(&bounds);
    let memory = ScopedMemory::new(&context);
    let sibling = memory.reserve(32).unwrap();
    let reader = fixture.store.read().unwrap();
    let mut visits = 0;
    let read = visit_observed_current_recipe(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        &memory,
        &mut |source| {
            visits += 1;
            assert!(matches!(
                source.matches(&expected)?,
                ControlFlow::Continue(true)
            ));
            Ok(ControlFlow::Break(()))
        },
    )
    .unwrap();
    assert!(read.is_break());
    assert_eq!(visits, 1);
    assert_eq!(memory.retained_bytes(), 32);
    drop(sibling);
    assert_eq!(memory.retained_bytes(), 0);
}

#[test]
fn a_replaced_physical_edition_is_refused_before_lending_its_recipe() {
    let fixture = item_fixture();
    mark_current(&fixture);
    let reader = fixture.store.read().unwrap();
    let table = fixture.tables.namespaces().unwrap();
    let key = fixture.source.key();
    let bytes = reader.get(table, &key).unwrap().unwrap();
    let mut replacement: NamespaceProduction = serde_json::from_slice(&bytes).unwrap();
    replacement.recipe.artifact =
        precision_reproducibility::ArtifactIdentity::new("different build").unwrap();
    assert_eq!(
        replacement.recipe.namespace().unwrap(),
        fixture.source.namespace
    );
    let replacement = encode_record(&replacement).unwrap();
    assert_ne!(replacement, bytes);
    let substituted = precision_binary_model::InputIdentity::of_content(&replacement);
    let reader = SecondProductionRead {
        reader: &reader,
        table: table.as_str(),
        key: &key,
        replacement: &replacement,
        visits: Cell::new(0),
    };
    let bounds = ResourceBounds::default();
    let context = crate::derived::tests::support::pass_context(&bounds);
    let memory = ScopedMemory::new(&context);
    let error = visit_observed_current_recipe(
        &reader,
        &fixture.tables,
        fixture.source.namespace,
        &memory,
        &mut |_| panic!("substituted recipe reached its consumer"),
    )
    .unwrap_err();
    let mut cause = std::error::Error::source(&error);
    let original = loop {
        let source = cause.expect("physical refusal retains its original cause");
        if let Some(binding) = source.downcast_ref::<ProductionBindingError>() {
            break binding;
        }
        cause = source.source();
    };
    assert!(
        matches!(original, ProductionBindingError::Identity { expected, actual }
        if *expected == fixture.source.edition.identity() && *actual == substituted)
    );
    assert_eq!(reader.visits.get(), 2);
    assert_eq!(memory.retained_bytes(), 0);
}

struct SecondProductionRead<'a, R> {
    reader: &'a R,
    table: &'a str,
    key: &'a [u8],
    replacement: &'a [u8],
    visits: Cell<usize>,
}

impl<R: StoreRead> StoreRead for SecondProductionRead<'_, R> {
    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        if table.as_str() != self.table || key != self.key {
            return self.reader.visit(table, key, visitor);
        }
        let visit = self.visits.get() + 1;
        self.visits.set(visit);
        self.reader.visit(table, key, &mut |key, value| {
            visitor(key, if visit == 2 { self.replacement } else { value })
        })
    }

    fn visit_table_metadata(
        &self,
        _: &mut TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        panic!("recipe resolution uses point visits")
    }
    fn visit_range(
        &self,
        _: TableName<'_>,
        _: Bound<&[u8]>,
        _: Bound<&[u8]>,
        _: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        panic!("recipe resolution uses point visits")
    }
    fn visit_last(
        &self,
        _: TableName<'_>,
        _: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        panic!("recipe resolution uses point visits")
    }
    fn get(&self, _: TableName<'_>, _: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        panic!("recipe resolution borrows entries")
    }
    fn scan_from(&self, _: TableName<'_>, _: &[u8], _: usize) -> Result<Vec<KeyValue>, StoreError> {
        panic!("recipe resolution uses point visits")
    }
    fn scan_range(
        &self,
        _: TableName<'_>,
        _: &[u8],
        _: &[u8],
        _: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        panic!("recipe resolution uses point visits")
    }
    fn last(&self, _: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
        panic!("recipe resolution uses point visits")
    }
    fn inspect_table(&self, _: TableName<'_>) -> Result<TableInspection, StoreError> {
        panic!("recipe resolution uses point visits")
    }
}
