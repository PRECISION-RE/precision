use crate::common::{
    native_publication::{NativeFixture, native_fixture},
    person,
};
use precision_claims::{Element, SelectedAnalysis, SelectedAnalysisSet};
use precision_journal::{
    AppendRequest, DerivedRecipe, Journal, ManifestEdit, PublicationResources,
};
use precision_static_analysis::NativeQualification;
use precision_store::Store;

/// Complete immutable source key of the namespace's only production in the first family.
pub(super) fn only_production_key(
    reader: &impl precision_store::StoreRead,
    namespace: &[u8],
) -> Vec<u8> {
    only_production(reader, "derived-namespaces-g1", namespace)
        .key()
        .to_vec()
}

fn only_production(
    reader: &impl precision_store::StoreRead,
    table: &str,
    namespace: &[u8],
) -> precision_store::KeyValue {
    use super::counting_store::{EDITION_SOURCE_KEY_LENGTH, NAMESPACE_DIGEST_LENGTH};

    assert_eq!(namespace.len(), NAMESPACE_DIGEST_LENGTH);
    let rows = reader
        .scan_from(
            precision_store::TableName::new(table).unwrap(),
            namespace,
            usize::MAX,
        )
        .unwrap();
    let mut productions = rows
        .into_iter()
        .take_while(|row| row.key().starts_with(namespace))
        .filter(|row| row.key().len() == EDITION_SOURCE_KEY_LENGTH);
    let production = productions
        .next()
        .expect("the namespace has a complete production");
    assert!(
        productions.next().is_none(),
        "the fixture has several productions for the namespace"
    );
    production
}

/// Replaces a production's measured memory while retaining its original physical identity.
pub(super) fn damage_production_measure(store: &impl Store, table: &str, namespace: &[u8]) {
    use precision_store::{StoreWriter, TableName};

    let production = only_production(&store.read().unwrap(), table, namespace);
    let damaged = misstate_unsigned_field(production.value(), "memory");
    let mut writer = store.write().unwrap();
    writer
        .put(TableName::new(table).unwrap(), production.key(), &damaged)
        .unwrap();
    writer.commit().unwrap();
}

/// Changes the number without changing the field's syntax or the record's length.
pub(super) fn misstate_unsigned_field(bytes: &[u8], field: &str) -> Vec<u8> {
    let needle = format!("\"{field}\":");
    let start = bytes
        .windows(needle.len())
        .position(|window| window == needle.as_bytes())
        .expect("the record names the field")
        + needle.len();
    let digits = bytes[start..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    assert!(
        digits != 0,
        "the record contains an unsigned number for {field}"
    );
    let mut edited = bytes.to_vec();
    let last = &mut edited[start + digits - 1];
    *last = if *last == b'9' { b'0' } else { *last + 1 };
    edited
}

/// Canonical element index key naming a claim the fixture did not publish.
pub(super) fn extra_element_key(source: &[u8]) -> Vec<u8> {
    use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};

    let element = Element::new(
        InputIdentity::of_content(b"unaccounted element"),
        StageAddress::RuntimeImage(VirtualAddress::new(1)),
    );
    let encoded = precision_project_format::encode_identity(&element).unwrap();
    let length = u32::try_from(encoded.len()).unwrap().to_be_bytes();
    let claim = [0xab; super::counting_store::NAMESPACE_DIGEST_LENGTH];
    [&length[..], &encoded, source, &claim].concat()
}

/// Registers and publishes the native namespace of `code` without selecting it; returns it with its claim count.
pub(super) fn publish_unselected<S: Store>(
    journal: &Journal<S>,
    code: &[u8],
) -> (precision_claims::NamespaceId, usize) {
    publish_fixture(journal, native_fixture(code))
}

/// Registers and stores a complete native fixture, returning its namespace and claim count.
pub(super) fn publish_fixture<S: Store>(
    journal: &Journal<S>,
    fixture: NativeFixture,
) -> (precision_claims::NamespaceId, usize) {
    let (namespace, claim_count, outcome) = publish_fixture_outcome(journal, fixture);
    assert!(
        matches!(
            outcome,
            precision_journal::PublicationOutcome::Stored { .. }
        ),
        "{outcome:?}"
    );
    (namespace, claim_count)
}

/// Registers and publishes a complete fixture, preserving its exact publication outcome.
pub(super) fn publish_fixture_outcome<S: Store>(
    journal: &Journal<S>,
    fixture: NativeFixture,
) -> (
    precision_claims::NamespaceId,
    usize,
    precision_journal::PublicationOutcome,
) {
    let namespace = fixture.recipe.namespace().unwrap();
    let claim_count = fixture.claims.len();
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot must complete");
    let reads = fixture
        .certificate(&snapshot, &fixture_selectors(&fixture))
        .unwrap();
    let outcome = journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            fixture.claims,
            reads,
            fixture.qualification,
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("publication must complete");
    (namespace, claim_count, outcome)
}

/// Closes the journal of `project` and keeps its files.
pub(super) fn closed(project: crate::common::Project) -> tempfile::TempDir {
    let crate::common::Project { directory, journal } = project;
    drop(journal);
    directory
}

/// Facts each claim of the oversized fixture names.
///
/// They make each claim row longer than the pass memory that a header, and the isolation of a namespace, need.
const OVERSIZED_CLAIM_FACTS: u32 = 32;

/// Fixture of `code` whose claim rows are longer than the pass memory of every other step of an open.
pub(super) fn fixture_with_oversized_claims(code: &[u8]) -> NativeFixture {
    with_oversized_claims(native_fixture(code))
}

/// Gives the claims of an existing execution the same dependencies, preserving its attestation.
pub(super) fn with_oversized_claims(fixture: NativeFixture) -> NativeFixture {
    use precision_claims::{FactComponent, FactKey, FactKind};
    use precision_types::{FieldIndex, FieldProperty};

    let element = source_element(&fixture);
    let facts: Vec<_> = (0..OVERSIZED_CLAIM_FACTS)
        .map(|index| {
            FactKey::builder()
                .element(element)
                .kind(FactKind::DataType)
                .build()
                .with_component(FactComponent::Field {
                    index: FieldIndex::new(index),
                    property: FieldProperty::Presence,
                })
        })
        .collect();
    fixture.derived_from(&facts)
}

/// Least pass memory that validates every header of the closed project.
pub(super) fn header_peak(directory: &tempfile::TempDir) -> u64 {
    least_pass_memory_without(directory, holds_a_header)
}

/// Whether the pass memory of `journal` left the header of a namespace unvalidated.
pub(super) fn holds_a_header(journal: &Journal<precision_store_redb::RedbStore>) -> bool {
    journal.unverified_namespaces().iter().any(|outcome| {
        outcome.operation == precision_journal::UnverifiedOperation::HeaderValidation
    })
}

/// Outcomes naming the attestation row of a namespace, whatever its other rows need.
pub(super) fn attestation_unverified(
    journal: &Journal<precision_store_redb::RedbStore>,
) -> Vec<precision_journal::NamespaceUnverified> {
    journal
        .unverified_namespaces()
        .into_iter()
        .filter(|outcome| {
            outcome.operation == precision_journal::UnverifiedOperation::AttestationRow
        })
        .collect()
}

/// Length of each attestation row of the closed project, key and value.
pub(super) fn attestation_row_lengths(directory: &tempfile::TempDir) -> Vec<u64> {
    use precision_store::{StoreRead as _, TableName};

    precision_store_redb::RedbStore::open(&crate::common::Project::store_path(directory))
        .unwrap()
        .read()
        .unwrap()
        .scan_from(
            TableName::new("derived-attestations-g1").unwrap(),
            &[],
            usize::MAX,
        )
        .unwrap()
        .iter()
        .map(|row| u64::try_from(row.key().len() + row.value().len()).unwrap())
        .collect()
}

/// Length of the largest attestation row of the closed project, key and value.
pub(super) fn largest_attestation_row(directory: &tempfile::TempDir) -> u64 {
    attestation_row_lengths(directory)
        .into_iter()
        .max()
        .expect("the fixture holds an attestation row")
}

/// Least pass memory admitting the root minimum and verifying the chosen namespace operation.
pub(super) fn least_pass_memory_without(
    directory: &tempfile::TempDir,
    held: impl Fn(&Journal<precision_store_redb::RedbStore>) -> bool,
) -> u64 {
    use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
    use precision_store_redb::RedbStore;
    let admitted = |limit| {
        eprintln!("minimum measurement: opening with pass memory {limit}");
        let result = match crate::common::open_journal(
            RedbStore::open(&crate::common::Project::store_path(directory)).unwrap(),
            directory.path(),
            ResourceBounds::builder().pass_memory_bytes(limit).build(),
        ) {
            Ok(std::ops::ControlFlow::Continue(journal)) => !held(&journal),
            Ok(std::ops::ControlFlow::Break(())) => {
                panic!("journal open stopped during minimum measurement")
            }
            Err(precision_journal::JournalError::Derived(
                precision_journal::DerivedError::Bound(ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: refused_limit,
                    attempted,
                }),
            )) => {
                assert_eq!(refused_limit, limit);
                assert!(attempted > limit);
                false
            }
            Err(other) => panic!("unexpected open refusal during minimum measurement: {other:?}"),
        };
        eprintln!("minimum measurement: pass memory {limit}, admitted {result}");
        result
    };
    let (mut low, mut high) = (1_u64, 2_u64);
    while !admitted(high) {
        high = high
            .checked_mul(2)
            .expect("fixture minimum has a finite admitted bracket");
    }
    assert!(!admitted(low) && admitted(high));
    while low + 1 < high {
        let middle = low + (high - low) / 2;
        if admitted(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

pub(super) fn publish_native(
    project: &crate::common::Project,
    capability: &precision_journal::ProducerCapability,
    snapshot: &precision_journal::ArbitrationSnapshot,
    fixture: NativeFixture,
) -> Result<precision_journal::PublicationOutcome, precision_journal::JournalError> {
    let reads = fixture.certificate(snapshot, &native_selectors(&fixture.qualification))?;
    let std::ops::ControlFlow::Continue(outcome) = project.journal.publish_namespace_fixture(
        capability,
        snapshot.revision(),
        fixture.claims,
        reads,
        fixture.qualification,
        &precision_journal::PublicationResources::builder()
            .producer(&fixture.run)
            .build(),
    )?
    else {
        panic!("native publication stopped");
    };
    Ok(outcome)
}

pub(super) fn select_request(recipe: &DerivedRecipe) -> AppendRequest {
    select_request_by(recipe, &person())
}

/// The selection of `recipe` made by `selected_by`.
pub(super) fn select_request_by(
    recipe: &DerivedRecipe,
    selected_by: &precision_attribution::TrackedAttribution,
) -> AppendRequest {
    select_every_request(&[recipe], selected_by)
}

/// The selection of each of `recipes` made by `selected_by`.
pub(super) fn select_every_request(
    recipes: &[&DerivedRecipe],
    selected_by: &precision_attribution::TrackedAttribution,
) -> AppendRequest {
    let selections = recipes
        .iter()
        .map(|recipe| {
            SelectedAnalysis::builder()
                .namespace(recipe.namespace().unwrap())
                .request(recipe.request.clone())
                .selected_by(selected_by.clone())
                .build()
        })
        .collect();
    let mut edits: Vec<_> = recipes
        .iter()
        .map(|recipe| ManifestEdit::add_input(recipe.request.input))
        .collect();
    edits.push(ManifestEdit::set_selected_analysis(
        SelectedAnalysisSet::new(selections).unwrap(),
    ));
    AppendRequest::builder()
        .attribution(person())
        .edits(Vec::new())
        .manifest_edits(edits)
        .build()
}

pub(super) fn source_element(fixture: &NativeFixture) -> Element {
    Element::new(
        fixture.recipe.request.input,
        fixture.qualification.references().first().unwrap().source(),
    )
}

/// Reads a fixture publishes: the queries of its qualification and the facts its claims are derived from.
fn fixture_selectors(fixture: &NativeFixture) -> Vec<precision_claims::ReadSelector> {
    let dependencies: std::collections::BTreeSet<_> = fixture
        .claims
        .iter()
        .flat_map(|claim| claim.content().dependencies().iter().copied())
        .collect();
    let mut selectors = native_selectors(&fixture.qualification);
    selectors.extend(
        dependencies
            .into_iter()
            .map(|fact| precision_claims::ReadSelector::Fact { fact }),
    );
    selectors
}

pub(super) fn native_selectors(
    qualification: &NativeQualification,
) -> Vec<precision_claims::ReadSelector> {
    qualification
        .return_queries()
        .iter()
        .map(|query| query.selector().clone())
        .collect()
}

/// Offset of the memory operand of the fixture code, which the variants change to publish distinct namespaces.
const OPERAND_OFFSET: usize = 6;

/// The fixture code with another memory operand: the same shape, another input, another namespace.
pub(super) fn call_then_memory_code_with_operand(operand: u8) -> Vec<u8> {
    let mut code = call_then_memory_code();
    code[OPERAND_OFFSET] = operand;
    code
}

pub(super) fn call_then_memory_code() -> Vec<u8> {
    let mut code = vec![0xcc; 0x30];
    code[..11].copy_from_slice(&[0xe8, 0x1b, 0, 0, 0, 0xa1, 0x28, 0x10, 0x40, 0, 0xc3]);
    code[0x20] = 0xc3;
    code
}

pub(super) fn native_output_error(
    failure: &precision_journal::JournalError,
) -> &precision_journal::DerivedOutputError {
    std::error::Error::source(failure)
        .unwrap()
        .source()
        .unwrap()
        .downcast_ref::<precision_journal::DerivedOutputError>()
        .unwrap()
}

/// The diagnostics of this test process, captured by one global subscriber.
///
/// A subscriber scoped to one test races with the callsites other tests register at the same time, so the process
/// installs one for good and each test finds its own line by what only it states.
pub(super) fn diagnostics() -> String {
    static CAPTURED: std::sync::OnceLock<std::sync::Arc<std::sync::Mutex<Vec<u8>>>> =
        std::sync::OnceLock::new();

    #[derive(Clone)]
    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let captured = CAPTURED.get_or_init(|| {
        let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = Sink(std::sync::Arc::clone(&captured));
        tracing::subscriber::set_global_default(
            tracing_subscriber::fmt()
                .without_time()
                .with_ansi(false)
                .with_writer(move || sink.clone())
                .finish(),
        )
        .unwrap();
        captured
    });
    String::from_utf8(captured.lock().unwrap().clone()).unwrap()
}

/// Bytes one block of [`chained_code`] takes.
const CHAIN_BLOCK: usize = 16;

/// Code of `blocks` blocks that each call the next and read one address: the namespace of its analysis keeps
/// `4 * blocks + 1` entries, so a namespace as large as a test needs can be built.
pub(super) fn chained_code(blocks: usize) -> Vec<u8> {
    let mut code = vec![0xcc; CHAIN_BLOCK * blocks + 1];
    for block in 0..blocks {
        let at = block * CHAIN_BLOCK;
        code[at..at + 11].copy_from_slice(&[0xe8, 0x0b, 0, 0, 0, 0xa1, 0x28, 0x10, 0x40, 0, 0xc3]);
    }
    code[CHAIN_BLOCK * blocks] = 0xc3;
    code
}

/// Publishes the fixture namespace with one refusal added, so that a row of each of the six item kinds is stored, and
/// returns its recipe.
pub(super) fn publish_with_a_refusal<S: Store>(journal: &Journal<S>) -> DerivedRecipe {
    publish_fixture_with_a_refusal(journal, native_fixture(&call_then_memory_code()))
}

/// Publishes `fixture` with one refusal added to its qualification.
pub(super) fn publish_fixture_with_a_refusal<S: Store>(
    journal: &Journal<S>,
    mut fixture: NativeFixture,
) -> DerivedRecipe {
    fixture.qualification.refusals.push(
        precision_claims::NativeQualificationRefusal::UnprovenRoot {
            address: precision_binary_model::VirtualAddress::new(
                precision_fixtures::SMALL_IMAGE_TEXT_ADDRESS + 0x20,
            ),
        },
    );
    let capability = journal
        .register_native_producer(fixture.recipe.clone())
        .unwrap();
    let snapshot = journal
        .arbitration_snapshot()
        .unwrap()
        .continue_value()
        .expect("snapshot completed");
    let reads = fixture
        .certificate(&snapshot, &fixture_selectors(&fixture))
        .unwrap();
    journal
        .publish_namespace_fixture(
            &capability,
            snapshot.revision(),
            fixture.claims,
            reads,
            fixture.qualification,
            &PublicationResources::builder()
                .producer(&fixture.run)
                .build(),
        )
        .unwrap()
        .continue_value()
        .expect("publication completed");
    fixture.recipe
}
