//! Rows longer than the pass memory, and a namespace the catalogue leaves in the store: neither refuses the open of the
//! project, and neither is mistaken for a namespace the view holds.

use std::sync::Arc;

use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_clock::SystemClock;
use precision_journal::{ArbitrationSnapshot, DerivedError, Journal};
use precision_resource_bounds::ResourceBounds;
use precision_store::Store as _;
use precision_store_redb::RedbStore;

use super::counting_store::{
    CLAIM_KIND_TAG, EDITION_SOURCE_KEY_LENGTH, NAMESPACE_DIGEST_LENGTH, READ_KIND_TAG,
};
use super::support::{
    attestation_row_lengths, attestation_unverified, call_then_memory_code, closed,
    fixture_with_oversized_claims, header_peak, holds_a_header, largest_attestation_row,
    least_pass_memory_without, publish_fixture, publish_fixture_with_a_refusal,
    publish_with_a_refusal, select_request,
};
use crate::common::Project;
use crate::common::native_publication::{
    NativeFixture, native_fixture_with_the_longest_attestation,
};

/// Pass memory one byte below the smallest claim row, where every header of the closed project validates.
fn below_every_claim_row(directory: &tempfile::TempDir) -> u64 {
    let smallest = stored_item_rows(directory)
        .into_iter()
        .filter(|(kind, _)| *kind == CLAIM_KIND_TAG)
        .map(|(_, length)| length)
        .min()
        .expect("the fixture holds a claim row");
    let limit = smallest - 1;
    assert!(
        !holds_a_header(&opened_under(directory, limit)),
        "only the claim rows may exceed {limit} bytes"
    );
    limit
}

fn selected_and_published() -> (Project, NamespaceId) {
    selected_fixture(fixture_with_oversized_claims(&call_then_memory_code()))
}

fn selected_fixture(fixture: NativeFixture) -> (Project, NamespaceId) {
    let project = Project::new();
    let recipe = fixture.recipe.clone();
    let (namespace, _) = publish_fixture(&project.journal, fixture);
    project
        .journal
        .append(&select_request(&recipe))
        .unwrap()
        .continue_value()
        .expect("selection completed");
    (project, namespace)
}

#[test]
fn a_bounded_catalogue_revision_preserves_root_facts_after_reopen() {
    let (project, _) = selected_and_published();
    let summary = |journal: &Journal<RedbStore>| {
        journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("summary completed")
    };
    let original = summary(&project.journal);
    let directory = closed(project);
    let limit = below_every_claim_row(&directory);
    let lowered = opened_under(&directory, limit);
    let bounded = summary(&lowered);

    assert_eq!(bounded.selected, 1);
    assert_eq!(bounded.namespace_count, 1);
    assert_eq!(bounded.cumulative_bytes, original.cumulative_bytes);
    assert_eq!(bounded.revision.canonical, original.revision.canonical);
    assert_eq!(bounded.revision.incarnation, original.revision.incarnation);
    assert_eq!(bounded.revision.derived, original.revision.derived);
    assert_ne!(bounded.revision.view, original.revision.view);
    drop(lowered);
    assert_eq!(summary(&opened_under(&directory, limit)), bounded);
}

#[test]
fn a_claim_row_longer_than_the_pass_memory_does_not_refuse_the_open() {
    let (project, namespace) = selected_and_published();
    let directory = closed(project);
    let limit = below_every_claim_row(&directory);

    let lowered = opened_under_result(&directory, limit)
        .expect("a namespace the bounds exclude must not refuse the whole project");

    let summary = lowered
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page completed")
        .items
        .into_iter()
        .find(|summary| summary.namespace == namespace)
        .expect("the namespace is listed");
    assert!(
        summary.memory > limit,
        "the namespace exceeds the bound, so a writer would hold it: {summary:?}"
    );
}

/// A snapshot built from the headers alone, which leaves every item part in the store, under `bounds`.
fn header_only_snapshot(
    project: &Project,
    bounds: ResourceBounds,
) -> Result<ArbitrationSnapshot, DerivedError> {
    let headers = project
        .journal
        .selection_headers()
        .unwrap()
        .continue_value()
        .expect("source operation completed");
    ArbitrationSnapshot::builder()
        .manifest(headers.manifest)
        .entities(Vec::new())
        .sequence(project.journal.last_sequence().unwrap())
        .catalog(headers.catalog)
        .bounds(bounds)
        .clock(Arc::new(SystemClock))
        .build()
}

#[test]
fn a_selected_current_namespace_left_in_the_store_that_no_bound_holds_out_is_refused_not_ignored() {
    let (project, namespace) = selected_and_published();

    let refused = header_only_snapshot(&project, ResourceBounds::default());

    assert!(
        matches!(&refused, Err(DerivedError::ItemsNotLoaded { namespace: named, .. }) if *named == namespace),
        "a view that silently drops a namespace it has no reason to drop is wrong: {:?}",
        refused.map(|_| ())
    );
}

#[test]
fn a_selected_current_namespace_left_in_the_store_because_a_bound_holds_it_out_supports_nothing() {
    let (project, _) = selected_and_published();
    let supported = project
        .journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed")
        .current_claims()
        .len();
    assert!(supported > 0);

    let held = header_only_snapshot(&project, ResourceBounds::builder().entry_count(1).build())
        .expect("the bound explains why the parts are not loaded");

    assert_eq!(held.current_claims().len(), 0);
}

/// Understates the production's memory without changing the encoded row length.
fn understate_memory(directory: &tempfile::TempDir) {
    let memory = first_header_memory(directory);
    record_memory(directory, understated_figure(memory));
}

/// A figure below `recorded` spelled with as many digits.
fn understated_figure(recorded: u64) -> u64 {
    let understated = "1".repeat(recorded.to_string().len()).parse().unwrap();
    assert!(understated < recorded);
    understated
}

#[test]
fn a_header_that_understates_the_memory_of_rows_too_long_to_copy_fences_its_namespace() {
    let (project, _) = selected_and_published();
    let directory = closed(project);
    let limit = below_every_claim_row(&directory);
    understate_memory(&directory);

    let reopened = opened_under(&directory, limit);

    let isolations = reopened.family_isolations();
    assert_eq!(isolations.len(), 1, "the namespace was fenced");
    assert!(
        matches!(
            &*isolations[0].cause,
            precision_journal::JournalError::Derived(DerivedError::NamespaceMeasureMismatch {
                measure: "retained memory",
                ..
            })
        ),
        "{:?}",
        isolations[0].cause
    );
}

#[test]
fn an_oversized_claim_whose_owner_row_is_missing_is_established_damage_of_its_namespace() {
    use precision_store::{StoreRead as _, StoreWriter as _, TableName};
    let (project, _) = selected_and_published();
    let directory = closed(project);
    let limit = below_every_claim_row(&directory);
    {
        let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
        let owners = TableName::new("derived-owners-g1").unwrap();
        let owner = store
            .read()
            .unwrap()
            .scan_from(owners, &[], usize::MAX)
            .unwrap()
            .remove(0);
        // The count of the owner rows stays what the headers account for: the row moves to a claim digest no claim has.
        let mut moved = owner.key().to_vec();
        moved[0] ^= 0xff;
        let mut writer = store.write().unwrap();
        writer.delete(owners, owner.key()).unwrap();
        writer.put(owners, &moved, &[]).unwrap();
        writer.commit().unwrap();
    }

    let reopened = opened_under(&directory, limit);

    let isolations = reopened.family_isolations();
    assert_eq!(isolations.len(), 1, "the namespace was fenced");
    assert!(
        matches!(
            &*isolations[0].cause,
            precision_journal::JournalError::Derived(DerivedError::MissingIndexRow { .. })
        ),
        "{:?}",
        isolations[0].cause
    );
}

#[test]
fn an_unchecked_index_names_the_memory_refusal_beside_the_original_count_mismatch() {
    use precision_journal::JournalError;
    use precision_store::{StoreRead as _, StoreWriter as _, TableName};

    let (project, namespace) = selected_fixture(fixture_with_oversized_claims(
        &super::support::call_then_memory_code_with_operand(193),
    ));
    let directory = closed(project);
    let limit = below_every_claim_row(&directory);
    {
        let store = RedbStore::open(&Project::store_path(&directory)).unwrap();
        let table = TableName::new("derived-elements-g1").unwrap();
        let entry = store
            .read()
            .unwrap()
            .scan_from(table, &[], 1)
            .unwrap()
            .remove(0);
        let suffix =
            &entry.key()[entry.key().len() - EDITION_SOURCE_KEY_LENGTH - NAMESPACE_DIGEST_LENGTH..];
        let mut extra = super::support::extra_element_key(&suffix[..EDITION_SOURCE_KEY_LENGTH]);
        let start = extra.len() - suffix.len();
        extra[start..].copy_from_slice(suffix);
        assert_ne!(extra, entry.key());
        let mut writer = store.write().unwrap();
        writer.put(table, &extra, &[]).unwrap();
        writer.commit().unwrap();
    }
    let before = crate::common::stored_rows(&directory);
    let start = super::support::diagnostics().len();
    let refusal = opened_under_result(&directory, limit).unwrap_err();
    assert!(
        matches!(
            refusal,
            JournalError::Derived(DerivedError::IndexRowCountMismatch { ref table, .. })
                if table == "derived-elements-g1"
        ),
        "{refusal:?}"
    );
    assert_eq!(crate::common::stored_rows(&directory), before);
    let diagnostics = super::support::diagnostics();
    let warnings: Vec<_> = diagnostics[start..]
        .lines()
        .filter(|line| {
            line.contains("pass memory prevented index verification")
                && line.contains(&format!("{namespace:?}"))
        })
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains(&limit.to_string()), "{warnings:?}");
}

/// Kind tag of an item key and the length of the value it holds, for every item row of the stored namespace.
fn stored_item_rows(directory: &tempfile::TempDir) -> Vec<(u8, u64)> {
    use precision_store::{StoreRead as _, TableName};
    let store = RedbStore::open(&Project::store_path(directory)).unwrap();
    let items = TableName::new("derived-items-g1").unwrap();
    store
        .read()
        .unwrap()
        .scan_from(items, &[], usize::MAX)
        .unwrap()
        .into_iter()
        .map(|row| {
            (
                row.key()[EDITION_SOURCE_KEY_LENGTH],
                u64::try_from(row.value().len()).unwrap(),
            )
        })
        .collect()
}

/// The retained memory the stored header records, read from the journal.
fn recorded_memory(journal: &Journal<RedbStore>) -> u64 {
    journal
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page completed")
        .items
        .remove(0)
        .memory
}

/// Rewrites the memory measured by a single immutable production.
fn record_memory(directory: &tempfile::TempDir, memory: u64) {
    record_figure(directory, "memory", memory);
}

/// Rewrites a measure and repairs the immutable keys so validation reaches the measured rows.
fn record_figure(directory: &tempfile::TempDir, member: &str, value: u64) {
    use precision_store::{StoreRead as _, StoreWriter as _, TableName};

    let store = RedbStore::open(&Project::store_path(directory)).unwrap();
    let rows = precision_fixtures::all_table_rows(&store);
    let control = rows["derived-namespaces-g1"]
        .iter()
        .find(|row| row.key().len() == NAMESPACE_DIGEST_LENGTH)
        .expect("the fixture has a logical control");
    let read = store.read().unwrap();
    let old = super::support::only_production_key(&read, control.key());
    let header = read
        .get(TableName::new("derived-namespaces-g1").unwrap(), &old)
        .unwrap()
        .expect("the control names a production");
    drop(read);
    let needle = format!("\"{member}\":").into_bytes();
    let start = header
        .windows(needle.len())
        .position(|window| window == needle)
        .expect("the header names the figure")
        + needle.len();
    let digits = header[start..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let spelled = value.to_string();
    assert_eq!(spelled.len(), digits, "the rewrite keeps the row length");
    let mut edited = header;
    edited[start..start + digits].copy_from_slice(spelled.as_bytes());
    let edition = InputIdentity::of_content(&edited);
    let old_edition =
        InputIdentity::from_digest(old[NAMESPACE_DIGEST_LENGTH..].try_into().unwrap());
    assert_ne!(
        edition, old_edition,
        "the edited record must change identity"
    );
    let new = [control.key(), edition.digest().as_slice()].concat();
    let old_text = old_edition.to_string();
    let control_text = std::str::from_utf8(control.value()).unwrap();
    assert_eq!(
        control_text.matches(&old_text).count(),
        2,
        "both roles use one production"
    );
    let updated_control = control_text.replace(&old_text, &edition.to_string());
    let mut writer = store.write().unwrap();
    for role in ["namespaces", "items", "attestations", "owners", "elements"] {
        let table = format!("derived-{role}-g1");
        let Some(entries) = rows.get(&table) else {
            continue;
        };
        let table = TableName::new(&table).unwrap();
        for row in entries {
            let key = row.key();
            let offset = match role {
                "owners" => NAMESPACE_DIGEST_LENGTH,
                "elements" => {
                    let length = u32::from_be_bytes(*key.first_chunk().expect("element length"));
                    size_of::<u32>() + usize::try_from(length).unwrap()
                }
                _ => 0,
            };
            let range = offset..offset + EDITION_SOURCE_KEY_LENGTH;
            if key.get(range.clone()) != Some(old.as_slice()) {
                continue;
            }
            let mut moved = key.to_vec();
            moved[range].copy_from_slice(&new);
            let value = if role == "namespaces" {
                edited.as_slice()
            } else {
                row.value()
            };
            writer.delete(table, key).unwrap();
            writer.put(table, &moved, value).unwrap();
        }
    }
    writer
        .put(
            TableName::new("derived-namespaces-g1").unwrap(),
            control.key(),
            updated_control.as_bytes(),
        )
        .unwrap();
    writer.commit().unwrap();
}

/// Reopens the project under `pass_memory` and returns its journal.
fn opened_under(directory: &tempfile::TempDir, pass_memory: u64) -> Journal<RedbStore> {
    crate::common::open_journal(
        RedbStore::open(&Project::store_path(directory)).unwrap(),
        directory.path(),
        ResourceBounds::builder()
            .pass_memory_bytes(pass_memory)
            .build(),
    )
    .unwrap()
    .continue_value()
    .expect("journal open completed")
}

/// The pass memory the fixture namespace is stored under, and the project closed.
fn stored(project: Project) -> (tempfile::TempDir, u64, Vec<(u8, u64)>) {
    let Project { directory, journal } = project;
    let memory = recorded_memory(&journal);
    drop(journal);
    let rows = stored_item_rows(&directory);
    (directory, memory, rows)
}

#[test]
fn the_header_memory_is_the_sum_of_the_stored_item_value_lengths() {
    let project = Project::new();
    let recipe = publish_with_a_refusal(&project.journal);
    project
        .journal
        .append(&select_request(&recipe))
        .unwrap()
        .continue_value()
        .expect("append completed");

    let (_directory, memory, rows) = stored(project);

    let kinds: std::collections::BTreeSet<u8> = rows.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        (1..=6).collect(),
        "the fixture holds a row of each of the six item kinds"
    );
    assert_eq!(
        memory,
        rows.iter().map(|(_, length)| length).sum::<u64>(),
        "the retained memory is counted in the unit the rows are stored in"
    );
}

#[test]
fn a_truthful_header_with_a_row_longer_than_the_pass_memory_is_held_and_never_fenced() {
    let (project, namespace) = selected_and_published();
    let (directory, memory, _) = stored(project);
    let limit = below_every_claim_row(&directory);

    let reopened = opened_under(&directory, limit);

    assert!(
        reopened.family_isolations().is_empty(),
        "an honest namespace is not fenced: {:?}",
        reopened.family_isolations()
    );
    let summary = reopened
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page completed")
        .items
        .remove(0);
    assert_eq!(summary.namespace, namespace);
    assert_eq!(summary.memory, memory);
    assert!(summary.memory > limit);
}

#[test]
fn a_pass_memory_at_or_one_below_the_recorded_memory_never_fences_the_namespace() {
    let (project, namespace) = selected_and_published();
    let (directory, memory, _) = stored(project);

    let at = opened_under(&directory, memory);
    assert!(at.family_isolations().is_empty());
    assert!(
        bytes_verified(&at),
        "the byte total is exact when no row is too long to build"
    );
    assert_eq!(
        at.arbitration_snapshot()
            .unwrap()
            .continue_value()
            .expect("snapshot completed")
            .namespace_state(namespace)
            .cloned(),
        Some(precision_journal::NamespaceState::Current),
        "a namespace that fits the pass memory exactly is current"
    );
    drop(at);

    let below = opened_under(&directory, memory - 1);
    assert!(
        below.family_isolations().is_empty(),
        "one byte over the pass memory is a bound to hold the namespace by, not damage: {:?}",
        below.family_isolations()
    );
    assert_eq!(recorded_memory(&below), memory);
    assert!(!bytes_verified(&below));
}

/// Opens the project with its header memory rewritten to `memory` under `pass_memory`, and returns the measure
/// the only fence names, with the memory the header recorded and the memory the rows walked to.
fn fenced_for_recorded_memory(
    directory: &tempfile::TempDir,
    memory: u64,
    pass_memory: u64,
) -> (&'static str, u64, u64) {
    record_memory(directory, memory);
    sole_measure_mismatch(&opened_under(directory, pass_memory))
}

/// The measure the only fence names, with the recorded figure and the walked one.
fn sole_measure_mismatch(journal: &Journal<RedbStore>) -> (&'static str, u64, u64) {
    let isolations = journal.family_isolations();
    assert_eq!(isolations.len(), 1, "the namespace was fenced");
    match &*isolations[0].cause {
        precision_journal::JournalError::Derived(DerivedError::NamespaceMeasureMismatch {
            measure,
            recorded,
            walked,
            ..
        }) => (measure, *recorded, *walked),
        other => panic!("a measure mismatch was required: {other:?}"),
    }
}

#[test]
fn a_header_one_below_the_memory_of_its_rows_is_fenced_above_and_at_the_pass_memory() {
    let (project, _) = selected_and_published();
    let (directory, memory, _) = stored(project);
    let limit = below_every_claim_row(&directory);

    let above_the_rows = fenced_for_recorded_memory(&directory, memory - 1, limit);

    assert_eq!(above_the_rows, ("retained memory", memory - 1, memory));
}

#[test]
fn a_header_at_or_below_the_pass_memory_that_understates_its_rows_is_fenced() {
    let (project, _) = selected_and_published();
    let (directory, memory, _) = stored(project);

    let understated = fenced_for_recorded_memory(&directory, memory - 1, memory);

    assert_eq!(understated, ("retained memory", memory - 1, memory));
}

#[test]
fn a_header_that_overstates_the_memory_of_its_rows_is_fenced() {
    let (project, _) = selected_and_published();
    let (directory, memory, _) = stored(project);

    let overstated = fenced_for_recorded_memory(&directory, memory + 1, memory + 1);

    assert_eq!(overstated, ("retained memory", memory + 1, memory));
}

#[test]
fn a_header_that_understates_its_rows_is_held_until_it_validates_and_then_fenced() {
    let (project, namespace) = selected_and_published();
    let (directory, memory, rows) = stored(project);
    let longest_read = rows
        .iter()
        .filter(|(kind, _)| *kind == READ_KIND_TAG)
        .map(|(_, length)| *length)
        .max()
        .expect("the fixture holds a read row");
    let peak = header_peak(&directory);
    assert!(
        longest_read < peak,
        "no read row is too long where its header validates: {longest_read} {peak}"
    );
    let limit = below_every_claim_row(&directory);
    record_memory(&directory, memory - 1);

    let held = opened_under(&directory, peak - 1);
    assert!(
        held.unverified_namespaces()
            .iter()
            .any(|outcome| outcome.namespace == namespace
                && outcome.operation == precision_journal::UnverifiedOperation::HeaderValidation),
        "one byte below its minimum the header is not validated"
    );
    assert!(
        held.family_isolations().is_empty(),
        "a header that was not validated proves no damage: {:?}",
        held.family_isolations()
    );
    drop(held);

    assert_eq!(
        sole_measure_mismatch(&opened_under(&directory, limit)),
        ("retained memory", memory - 1, memory)
    );
}

#[test]
fn a_pass_memory_at_or_one_below_the_longest_value_never_fences_the_namespace() {
    let project = Project::new();
    let recipe = publish_fixture_with_a_refusal(
        &project.journal,
        fixture_with_oversized_claims(&call_then_memory_code()),
    );
    project
        .journal
        .append(&select_request(&recipe))
        .unwrap()
        .continue_value()
        .expect("append completed");
    let (directory, memory, rows) = stored(project);
    let longest = rows.iter().map(|(_, length)| *length).max().unwrap();
    assert!(longest < memory, "the longest row is one of several");

    for pass_memory in [longest, longest - 1] {
        let reopened = opened_under(&directory, pass_memory);
        assert!(
            reopened.family_isolations().is_empty(),
            "pass memory {pass_memory}: {:?}",
            reopened.family_isolations()
        );
        assert_eq!(recorded_memory(&reopened), memory);
    }
}

/// The retained memory of the first logical namespace's production.
fn first_header_memory(directory: &tempfile::TempDir) -> u64 {
    use precision_store::{StoreRead as _, TableName};
    let store = RedbStore::open(&Project::store_path(directory)).unwrap();
    let reader = store.read().unwrap();
    let table = TableName::new("derived-namespaces-g1").unwrap();
    let control = reader.scan_from(table, &[], 1).unwrap().remove(0);
    assert_eq!(control.key().len(), NAMESPACE_DIGEST_LENGTH);
    let source = super::support::only_production_key(&reader, control.key());
    let header = reader
        .get(table, &source)
        .unwrap()
        .expect("the production is stored");
    let needle = b"\"memory\":";
    let start = header
        .windows(needle.len())
        .position(|window| window == needle)
        .expect("the header names the memory")
        + needle.len();
    String::from_utf8(
        header[start..]
            .iter()
            .copied()
            .take_while(u8::is_ascii_digit)
            .collect(),
    )
    .unwrap()
    .parse()
    .unwrap()
}

#[test]
fn an_isolation_beside_a_held_namespace_never_copies_its_oversized_claim() {
    use super::counting_store::CountingStore;
    use super::support::call_then_memory_code_with_operand;

    let project = Project::new();
    for operand in 1..=2 {
        publish_fixture(
            &project.journal,
            fixture_with_oversized_claims(&call_then_memory_code_with_operand(operand)),
        );
    }
    let directory = closed(project);
    let limit = below_every_claim_row(&directory);
    record_memory(&directory, first_header_memory(&directory) - 1);

    let store = CountingStore::open(&Project::store_path(&directory)).unwrap();
    let copied = store.copied_rows.clone();
    let reopened = crate::common::open_journal(
        store,
        directory.path(),
        ResourceBounds::builder().pass_memory_bytes(limit).build(),
    )
    .unwrap()
    .continue_value()
    .expect("journal open completed");

    assert_eq!(
        reopened.family_isolations().len(),
        1,
        "the damaged namespace was fenced"
    );
    let too_long: Vec<_> = copied
        .lock()
        .unwrap()
        .iter()
        .filter(|(table, _, length)| {
            table == "derived-items-g1" && u64::try_from(*length).unwrap() > limit
        })
        .map(|(_, key, length)| (key[EDITION_SOURCE_KEY_LENGTH], *length))
        .collect();
    assert_eq!(
        too_long,
        Vec::<(u8, usize)>::new(),
        "a row longer than the pass memory was copied out of the store"
    );
}

/// Whether the byte total of the only namespace is projected as verified exactly.
fn bytes_verified(journal: &Journal<RedbStore>) -> bool {
    journal
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page completed")
        .items
        .remove(0)
        .bytes_verified
}

/// The stored byte total of the only namespace, read from its summary.
fn recorded_bytes(journal: &Journal<RedbStore>) -> u64 {
    journal
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page completed")
        .items
        .remove(0)
        .bytes
}

#[test]
fn a_byte_total_below_what_the_walk_measured_beside_a_row_too_long_to_copy_is_fenced() {
    let (project, _) = selected_and_published();
    let bytes = recorded_bytes(&project.journal);
    let directory = closed(project);
    let limit = below_every_claim_row(&directory);
    let understated = understated_figure(bytes);
    record_figure(&directory, "bytes", understated);

    let reopened = opened_under(&directory, limit);

    let isolations = reopened.family_isolations();
    assert_eq!(isolations.len(), 1, "the namespace was fenced");
    assert!(
        matches!(
            &*isolations[0].cause,
            precision_journal::JournalError::Derived(DerivedError::NamespaceMeasureMismatch {
                measure: "byte total",
                ..
            })
        ),
        "{:?}",
        isolations[0].cause
    );
}

#[test]
fn a_byte_total_above_what_the_walk_measured_beside_a_row_too_long_to_copy_is_not_verified_and_not_fenced()
 {
    let (project, _) = selected_and_published();
    let bytes = recorded_bytes(&project.journal);
    let directory = closed(project);
    let limit = below_every_claim_row(&directory);
    record_figure(&directory, "bytes", bytes + 1);

    let reopened = opened_under(&directory, limit);

    assert!(
        reopened.family_isolations().is_empty(),
        "the walk is a lower bound beside a claim too long to build: {:?}",
        reopened.family_isolations()
    );
    assert_eq!(recorded_bytes(&reopened), bytes + 1);
    assert!(
        !bytes_verified(&reopened),
        "the figure is projected as not verified beside a row too long to build"
    );
}

#[test]
fn a_byte_total_that_is_wrong_in_either_direction_is_fenced_when_every_row_is_copied() {
    for wrong in [-1_i64, 1] {
        let (project, _) = selected_and_published();
        let Project { directory, journal } = project;
        let bytes = recorded_bytes(&journal);
        drop(journal);
        record_figure(
            &directory,
            "bytes",
            bytes.checked_add_signed(wrong).unwrap(),
        );

        let reopened = opened_under(
            &directory,
            ResourceBounds::default().limit(precision_resource_bounds::ResourceBound::PassMemory),
        );

        let isolations = reopened.family_isolations();
        assert_eq!(isolations.len(), 1, "{wrong}");
        assert!(
            matches!(
                &*isolations[0].cause,
                precision_journal::JournalError::Derived(DerivedError::NamespaceMeasureMismatch {
                    measure: "byte total",
                    recorded,
                    walked,
                    ..
                }) if *recorded == bytes.checked_add_signed(wrong).unwrap() && *walked == bytes
            ),
            "{:?}",
            isolations[0].cause
        );
    }
}

#[test]
fn an_attestation_that_fits_does_not_hide_a_claim_larger_than_its_limit() {
    let fixture = native_fixture_with_the_longest_attestation(&call_then_memory_code());
    let (project, namespace) = selected_fixture(super::support::with_oversized_claims(fixture));
    let (directory, memory, rows) = stored(project);
    let attestation_row = largest_attestation_row(&directory);
    assert!(
        rows.iter()
            .any(|&(kind, length)| kind == CLAIM_KIND_TAG && length > attestation_row)
    );

    let reopened = opened_under_result(&directory, attestation_row)
        .expect("validating a borrowed row never refuses the open");

    assert_eq!(attestation_unverified(&reopened), []);
    assert!(reopened.unverified_namespaces().iter().any(|outcome| {
        outcome.namespace == namespace
            && outcome.operation == precision_journal::UnverifiedOperation::RowValidation
            && outcome.limit == attestation_row
            && outcome.figure.bytes() > attestation_row
    }));
    assert!(
        reopened.family_isolations().is_empty(),
        "no damage was established: {:?}",
        reopened.family_isolations()
    );
    let summary = reopened
        .namespace_summaries_page(None, None, 16)
        .unwrap()
        .continue_value()
        .expect("summary page completed")
        .items
        .remove(0);
    assert_eq!(summary.namespace, namespace);
    assert_eq!(summary.memory, memory);
    assert!(
        summary.memory > attestation_row,
        "the recorded memory is what holds the namespace"
    );
}

#[test]
fn the_open_charges_each_attestation_row_alone() {
    use super::support::call_then_memory_code_with_operand;
    let project = Project::new();
    for operand in 1..=3 {
        publish_fixture(
            &project.journal,
            native_fixture_with_the_longest_attestation(&call_then_memory_code_with_operand(
                operand,
            )),
        );
    }
    let directory = closed(project);
    let mut rows = attestation_row_lengths(&directory);
    rows.sort_unstable();
    assert_eq!(rows.len(), 3);

    let least = least_pass_memory_without(&directory, |journal| {
        !attestation_unverified(journal).is_empty()
    });

    assert!(
        least < rows[0] + rows[1],
        "{least} bytes validate every attestation row, less than two rows of {rows:?} together"
    );
    let reopened = opened_under(&directory, least);
    assert!(
        reopened.family_isolations().is_empty(),
        "{:?}",
        reopened.family_isolations()
    );
    assert_eq!(
        reopened
            .namespace_summaries_page(None, None, 16)
            .unwrap()
            .continue_value()
            .expect("summary page completed")
            .items
            .len(),
        3,
        "every namespace is served"
    );
}

/// Outcomes of the attestation rows whose own length exceeds the pass memory of `journal`.
fn attestation_rows_too_long(
    journal: &Journal<RedbStore>,
) -> Vec<precision_journal::NamespaceUnverified> {
    let mut outcomes = attestation_unverified(journal);
    outcomes.retain(|outcome| {
        matches!(
            outcome.figure,
            precision_journal::UnverifiedFigure::Exact(_)
        )
    });
    outcomes
}

#[test]
fn below_the_attestation_row_every_namespace_is_unverified_and_the_project_opens() {
    use super::support::call_then_memory_code_with_operand;
    use precision_journal::{NamespaceUnverified, UnverifiedFigure, UnverifiedOperation};
    let project = Project::new();
    let mut namespaces = Vec::new();
    for operand in 1..=3 {
        namespaces.push(
            publish_fixture(
                &project.journal,
                native_fixture_with_the_longest_attestation(&call_then_memory_code_with_operand(
                    operand,
                )),
            )
            .0,
        );
    }
    let directory = closed(project);
    let limit = largest_attestation_row(&directory) - 1;

    let reopened = opened_under_result(&directory, limit).expect(
        "the attestation row of a namespace is its own outcome, never a refusal of the open",
    );

    let mut expected: Vec<NamespaceUnverified> = namespaces
        .iter()
        .map(|namespace| NamespaceUnverified {
            namespace: *namespace,
            operation: UnverifiedOperation::AttestationRow,
            limit,
            figure: UnverifiedFigure::Exact(limit + 1),
        })
        .collect();
    expected.sort();
    assert!(
        !holds_a_header(&reopened),
        "the attestation rows alone hold the namespaces"
    );
    assert_eq!(attestation_rows_too_long(&reopened), expected);
    assert!(
        reopened.family_isolations().is_empty(),
        "nothing is fenced: {:?}",
        reopened.family_isolations()
    );
    let snapshot = reopened
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    for namespace in &namespaces {
        assert_eq!(
            snapshot.namespace_state(*namespace),
            None,
            "nothing of an unverified namespace is served"
        );
    }
    drop((snapshot, reopened));
    assert_eq!(
        attestation_rows_too_long(&opened_under(&directory, limit + 1)),
        [],
        "the pass memory of the row itself admits it"
    );
}

/// Reopens the project under `pass_memory`, returning the refusal of the open.
fn opened_under_result(
    directory: &tempfile::TempDir,
    pass_memory: u64,
) -> Result<Journal<RedbStore>, precision_journal::JournalError> {
    crate::common::open_journal(
        RedbStore::open(&Project::store_path(directory)).unwrap(),
        directory.path(),
        ResourceBounds::builder()
            .pass_memory_bytes(pass_memory)
            .build(),
    )
    .map(|outcome| outcome.continue_value().expect("journal open completed"))
}

#[test]
fn below_the_header_minimum_every_namespace_is_unverified_and_raising_the_pass_memory_serves_it() {
    use precision_journal::{NamespaceUnverified, UnverifiedFigure, UnverifiedOperation};
    let (project, namespace) = selected_and_published();
    let (directory, _, _) = stored(project);
    let header_unverified = |limit: u64| -> Option<NamespaceUnverified> {
        opened_under_result(&directory, limit)
            .expect("the root minimum is admitted at the measured header boundary")
            .unverified_namespaces()
            .into_iter()
            .find(|outcome| outcome.operation == UnverifiedOperation::HeaderValidation)
    };
    let least = header_peak(&directory);

    let below = header_unverified(least - 1).expect("one byte below the minimum");

    assert_eq!(below.namespace, namespace);
    assert_eq!(below.limit, least - 1);
    assert!(
        matches!(below.figure, UnverifiedFigure::LowerBound(bytes) if bytes > below.limit),
        "the codec scratch gives a lower bound: {below:?}"
    );
    assert!(
        header_unverified(below.figure.bytes())
            .is_none_or(|raised| raised.figure.bytes() > below.figure.bytes()),
        "raising the pass memory to the reported figure serves the namespace or reports a higher lower bound"
    );
}

#[test]
fn a_revision_names_the_namespaces_the_pass_memory_holds_out() {
    let (project, _) = selected_fixture(native_fixture_with_the_longest_attestation(
        &call_then_memory_code(),
    ));
    let (directory, _, _) = stored(project);
    let attestation_row = largest_attestation_row(&directory);
    let revision_under = |pass_memory: u64| {
        let journal = opened_under_result(&directory, pass_memory).unwrap();
        assert_eq!(
            attestation_unverified(&journal).is_empty(),
            pass_memory == attestation_row
        );
        journal
            .analysis_summary()
            .unwrap()
            .continue_value()
            .expect("source operation completed")
            .revision
    };

    let served = revision_under(attestation_row);
    let limit = attestation_row - 1;
    let held = revision_under(limit);

    assert_eq!(
        (served.canonical, served.incarnation, served.derived),
        (held.canonical, held.incarnation, held.derived),
        "only the view tells the two apart"
    );
    assert_ne!(
        served.view, held.view,
        "a token bound while the namespace was served is stale once it is held"
    );
    assert_eq!(
        held,
        revision_under(limit),
        "the same held-out set gives the same revision"
    );
}
