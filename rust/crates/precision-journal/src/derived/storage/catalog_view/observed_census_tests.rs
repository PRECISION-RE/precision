use std::cell::Cell;
use std::ops::Bound;

use precision_store::{
    EntryVisitor, KeyValue, Store, StoreError, TableInspection, TableMetadataVisitor, TableName,
    VisitOutcome,
};

use super::*;
use crate::derived::part_plan::PartPlan;
use crate::derived::storage::editions::index_key::EditionIndexKeyError;
use crate::derived::storage::editions::tests::item_fixture::{
    all_kinds_candidate, item_fixture, item_fixture_with_qualification,
};

struct OwnerProbe<'view, R> {
    reader: &'view R,
    owners: TableName<'view>,
    stable: bool,
    substitute_owner: Cell<bool>,
    visits: Cell<usize>,
}

impl<R: StoreRead> StoreRead for OwnerProbe<'_, R> {
    fn has_stable_read_view(&self) -> bool {
        self.stable && self.reader.has_stable_read_view()
    }

    fn visit(
        &self,
        table: TableName<'_>,
        key: &[u8],
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        if table.as_str() != self.owners.as_str() {
            return self.reader.visit(table, key, visitor);
        }
        self.visits.set(self.visits.get() + 1);
        self.reader.visit(table, key, &mut |key, value| {
            let value = if self.substitute_owner.get() {
                b"invalid owner"
            } else {
                value
            };
            visitor(key, value)
        })
    }

    fn visit_table_metadata(
        &self,
        visitor: &mut TableMetadataVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.reader.visit_table_metadata(visitor)
    }

    fn visit_range(
        &self,
        table: TableName<'_>,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.reader.visit_range(table, start, end, visitor)
    }

    fn visit_last(
        &self,
        table: TableName<'_>,
        visitor: &mut EntryVisitor<'_>,
    ) -> Result<VisitOutcome, StoreError> {
        self.reader.visit_last(table, visitor)
    }

    fn get(&self, table: TableName<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        self.reader.get(table, key)
    }

    fn scan_from(
        &self,
        table: TableName<'_>,
        start: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.reader.scan_from(table, start, limit)
    }

    fn scan_range(
        &self,
        table: TableName<'_>,
        start: &[u8],
        end: &[u8],
        limit: usize,
    ) -> Result<Vec<KeyValue>, StoreError> {
        self.reader.scan_range(table, start, end, limit)
    }

    fn last(&self, table: TableName<'_>) -> Result<Option<KeyValue>, StoreError> {
        self.reader.last(table)
    }

    fn inspect_table(&self, table: TableName<'_>) -> Result<TableInspection, StoreError> {
        self.reader.inspect_table(table)
    }
}

#[test]
fn stable_catalogue_reads_reuse_the_census_for_materialization() {
    let fixture = item_fixture_with_qualification();
    fixture.install_catalogue();
    let reader = fixture.store.read().unwrap();
    let probe = OwnerProbe {
        reader: &reader,
        owners: fixture.tables.owners().unwrap(),
        stable: true,
        substitute_owner: Cell::new(false),
        visits: Cell::new(0),
    };
    let bounds = ResourceBounds::default();
    let selected = SelectedAnalysisSet::default();
    let headers = read_catalog_view(&probe, &|_, _| PartPlan::NONE, &selected, &bounds)
        .unwrap()
        .continue_value()
        .expect("header census completes");
    let census_visits = probe.visits.replace(0);
    assert!(
        census_visits > 0,
        "the census verifies the stored owner rows"
    );
    let all = read_catalog_view(&probe, &|_, _| PartPlan::ALL, &selected, &bounds)
        .unwrap()
        .continue_value()
        .expect("full catalogue read completes");
    assert_eq!(probe.visits.get(), census_visits);
    let namespace = fixture.source.namespace;
    assert!(matches!(
        &headers.catalog.namespaces[&namespace].claims,
        Part::Stored
    ));
    let loaded = &all.catalog.namespaces[&namespace];
    let expected = all_kinds_candidate();
    assert!(matches!(&loaded.claims, Part::Loaded(claims) if claims == &expected.claims));
    assert!(matches!(&loaded.reads,
        Part::Loaded(reads) if reads.observations() == expected.reads.observations()));
    assert!(matches!((&loaded.qualification, &expected.qualification),
        (Part::Loaded(Some(actual)), Some(expected))
            if actual.mapping == expected.mapping && actual.references == expected.references
                && actual.return_reads == expected.return_reads
                && actual.return_queries == expected.return_queries && actual.refusals == expected.refusals));
    assert_eq!(headers.view, all.view);
}

#[test]
fn an_unstable_reader_rechecks_owner_rows_after_the_census() {
    let fixture = item_fixture();
    fixture.install_catalogue();
    let reader = fixture.store.read().unwrap();
    let probe = OwnerProbe {
        reader: &reader,
        owners: fixture.tables.owners().unwrap(),
        stable: false,
        substitute_owner: Cell::new(false),
        visits: Cell::new(0),
    };
    let selected = SelectedAnalysisSet::default();
    let Err(refusal) = read_catalog_view(
        &probe,
        &|_, _| {
            assert!(probe.visits.get() > 0, "the census ran before the plan");
            probe.substitute_owner.set(true);
            PartPlan::ALL
        },
        &selected,
        &ResourceBounds::default(),
    ) else {
        panic!("the changed owner must be checked");
    };
    assert!(
        matches!(refusal, JournalError::Derived(DerivedError::StoredRow(cause))
        if matches!(cause.downcast_ref::<EditionIndexKeyError>(), Some(EditionIndexKeyError::NonemptyValue { .. })))
    );
}
