//! Builders shared by the integration tests of the journal.

pub(crate) mod native_publication;
mod recorded_rows;
pub(crate) use recorded_rows::RecordedRows;
#[cfg(test)]
pub(crate) use recorded_rows::tests::assert_name_charge_boundary;

pub(crate) mod store_rows;
pub(crate) use store_rows::stored_rows;
#[cfg(feature = "fault-injection")]
pub(crate) use store_rows::{canonical_rows, table_rows};

#[cfg(feature = "fault-injection")]
/// Cache table of the snapshot generation of each payload, in the store layout before the witness-keyed stamp.
pub(crate) const LEGACY_CACHE_GENERATIONS_TABLE: precision_store::TableName<'static> =
    precision_store::table_name!("derived-cache-generations");
#[cfg(feature = "fault-injection")]
/// Cache table of the view stamp of each payload, in the store layout before the witness-keyed stamp.
pub(crate) const LEGACY_CACHE_REVISIONS_TABLE: precision_store::TableName<'static> =
    precision_store::table_name!("derived-cache-revisions");

use std::fs;
use std::path::PathBuf;

use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
    TrackedAttribution, TrackingLevel,
};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, Element, EvidenceClass, FactValue, NameRole, Producer, ProducerName,
    ProducerVersion, SourceClass, SymbolName,
};
use precision_journal::{
    AppendRequest, ClaimEdit, EntityEdit, Journal, ManifestEdit, RevisionName,
};
use precision_project_format::{
    ClaimState, EntityPath, MergeEvidence, MergeRecord, ProjectFile, ProjectManifest, replace_file,
};
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;
use precision_store_redb::RedbStore;

pub(crate) fn open_journal<S: Store>(
    store: S,
    root: &std::path::Path,
    bounds: ResourceBounds,
) -> Result<std::ops::ControlFlow<(), Journal<S>>, precision_journal::JournalError> {
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    Journal::open(store, root, bounds, &memory, &|| Ok(()))
}

#[cfg(feature = "fault-injection")]
pub(crate) fn open_journal_for_versions<S: Store>(
    store: S,
    root: &std::path::Path,
    bounds: ResourceBounds,
    clock: std::sync::Arc<dyn precision_clock::Clock>,
    schema: &precision_journal::StoreSchemaVersion,
    format: precision_project_format::FormatVersion,
) -> Result<std::ops::ControlFlow<(), Journal<S>>, precision_journal::JournalError> {
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    Journal::open_for_versions()
        .store(store)
        .root(root)
        .bounds(bounds)
        .clock(clock)
        .schema_version(schema)
        .format_version(format)
        .memory(&memory)
        .checkpoint(&|| Ok(()))
        .call()
}

/// Journal with a simulated storage disk and a real canonical tree directory.
#[cfg(feature = "fault-injection")]
pub(crate) fn journal_on_power_cut_disk(
    disk: &precision_store_redb::PowerCutDisk,
    directory: &tempfile::TempDir,
) -> Journal<RedbStore> {
    let store = RedbStore::open_with_backend(disk.backend()).unwrap();
    let bounds = ResourceBounds::default();
    let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
    expect_journal(Journal::open(store, directory.path(), bounds, &memory, &|| Ok(())).unwrap())
}

fn expect_journal(outcome: std::ops::ControlFlow<(), Journal<RedbStore>>) -> Journal<RedbStore> {
    match outcome {
        std::ops::ControlFlow::Continue(journal) => journal,
        std::ops::ControlFlow::Break(()) => panic!("test journal opening stopped"),
    }
}

/// A project directory with a journal over a redb store kept in it.
pub(crate) struct Project {
    pub(crate) directory: tempfile::TempDir,
    pub(crate) journal: Journal<RedbStore>,
}

impl Project {
    /// A new project: the default manifest is in the tree, as the project coordinator leaves it.
    pub(crate) fn new() -> Self {
        Self::with_bounds(ResourceBounds::default())
    }

    /// A new project with the same admission bounds on writes and subsequent reads.
    pub(crate) fn with_bounds(bounds: ResourceBounds) -> Self {
        let directory = tempfile::tempdir().unwrap();
        replace_file(
            &directory.path().join(ProjectFile::manifest_path()),
            &ProjectManifest::builder().build().to_bytes().unwrap(),
        )
        .unwrap();
        let journal = Self::open_journal(&directory, bounds);
        Self { directory, journal }
    }

    fn open_journal(directory: &tempfile::TempDir, bounds: ResourceBounds) -> Journal<RedbStore> {
        let store = RedbStore::open(&Self::store_path(directory)).unwrap();
        let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
        expect_journal(Journal::open(store, directory.path(), bounds, &memory, &|| Ok(())).unwrap())
    }

    pub(crate) fn store_path(directory: &tempfile::TempDir) -> PathBuf {
        directory.path().join("state.redb")
    }

    pub(crate) fn recover(
        &self,
    ) -> Result<
        std::ops::ControlFlow<(), precision_journal::RecoveryReport>,
        precision_journal::JournalError,
    > {
        let memory = precision_resource_bounds::ScopedMemory::new(self.journal.bounds());
        self.journal.recover(None, &memory, &|| Ok(()))
    }

    /// The journal closed, the store read by `read`, and the journal opened again with the same bounds.
    pub(crate) fn read_closed<T>(self, read: impl FnOnce(&RedbStore) -> T) -> (Self, T) {
        let bounds = *self.journal.bounds();
        let Self { directory, journal } = self;
        drop(journal);
        let store = RedbStore::open(&Self::store_path(&directory)).unwrap();
        let value = read(&store);
        drop(store);
        let journal = Self::open_journal(&directory, bounds);
        (Self { directory, journal }, value)
    }

    /// The journal opened again on the same directory, as after a restart.
    pub(crate) fn reopened(self) -> Self {
        let bounds = *self.journal.bounds();
        self.reopened_with_bounds(bounds)
    }

    /// A restart applying explicitly changed resource budgets.
    pub(crate) fn reopened_with_bounds(self, bounds: ResourceBounds) -> Self {
        let Self { directory, journal } = self;
        drop(journal);
        let journal = Self::open_journal(&directory, bounds);
        Self { directory, journal }
    }

    pub(crate) fn root(&self) -> PathBuf {
        self.directory.path().to_path_buf()
    }

    /// Path of the entity file of the element at `address` in the tree.
    pub(crate) fn file_of(&self, address: u64) -> PathBuf {
        path_in(&self.directory, address)
    }

    pub(crate) fn read_file(&self, address: u64) -> Option<Vec<u8>> {
        fs::read(self.file_of(address)).ok()
    }

    /// Bytes of the entity file of `element` in the tree.
    pub(crate) fn read_file_of(&self, element: Element) -> Option<Vec<u8>> {
        fs::read(path_of_element(&self.directory, element)).ok()
    }
}

/// Path of the entity file of the element at `address` under the project `directory`.
pub(crate) fn path_in(directory: &tempfile::TempDir, address: u64) -> PathBuf {
    path_of_element(directory, element(address))
}

/// Path of the entity file of `element` under the project `directory`.
pub(crate) fn path_of_element(directory: &tempfile::TempDir, element: Element) -> PathBuf {
    EntityPath::for_element(element)
        .relative_path()
        .split('/')
        .fold(directory.path().to_path_buf(), |path, component| {
            path.join(component)
        })
}

/// The element at `address` of the input the tests analyse.
pub(crate) fn element(address: u64) -> Element {
    element_of(input(), address)
}

/// The element at `address` of `input`.
pub(crate) fn element_of(input: InputIdentity, address: u64) -> Element {
    Element::new(
        input,
        StageAddress::RuntimeImage(VirtualAddress::new(address)),
    )
}

pub(crate) fn input() -> InputIdentity {
    InputIdentity::of_content(b"the analysed image")
}

pub(crate) fn other_input() -> InputIdentity {
    InputIdentity::of_content(b"another build")
}

pub(crate) fn revision(name: &str) -> RevisionName {
    RevisionName::new(name).unwrap()
}

pub(crate) fn record(client: &str, author: &str, model: Option<&str>) -> AttributionRecord {
    let builder = AttributionRecord::builder()
        .client(ClientName::new(client).unwrap())
        .author(AuthorName::new(author).unwrap());
    match model {
        Some(model) => builder
            .llm(LlmParticipation::new(
                Some(ModelName::new(model).unwrap()),
                DecisionOrigin::Llm,
            ))
            .build(),
        None => builder.build(),
    }
}

pub(crate) fn attribution(level: TrackingLevel, client: &str, author: &str) -> TrackedAttribution {
    level.project(&record(client, author, None))
}

/// The attribution of a person using the command line, at the complete level.
pub(crate) fn person() -> TrackedAttribution {
    attribution(TrackingLevel::Complete, "cli", "operator")
}

/// A claim of `source` naming the element at `address` of the input the tests analyse `name`.
pub(crate) fn name_claim(address: u64, name: &str, source: SourceClass) -> Claim {
    name_claim_on(input(), address, name, source)
}

pub(crate) fn claim_deletion_record(address: u64, kept: ClaimState) -> MergeRecord {
    let claim = name_claim(address, "contested", SourceClass::HumanDecision);
    let base = match kept {
        ClaimState::Retracted => ClaimState::Active,
        ClaimState::Active => ClaimState::Retracted,
        ClaimState::Absent => panic!("the retained conflict state must exist"),
    };
    MergeRecord::builder()
        .merge(MergeEvidence::ClaimDeletion {
            element: claim.content().element(),
            claim: claim.id(),
            base,
            kept,
        })
        .bounds(&ResourceBounds::default())
        .build()
        .unwrap()
}

/// A claim of `source` naming the element at `address` of `input` `name`.
pub(crate) fn name_claim_on(
    input: InputIdentity,
    address: u64,
    name: &str,
    source: SourceClass,
) -> Claim {
    let content = ClaimContent::builder()
        .bounds(&precision_resource_bounds::ResourceBounds::default())
        .element(element_of(input, address))
        .value(FactValue::Name {
            name: SymbolName::new(name).unwrap(),
            role: NameRole::Primary,
        })
        .source(source)
        .producer(
            Producer::builder()
                .name(ProducerName::new("test-producer").unwrap())
                .version(ProducerVersion::new("1.0.0").unwrap())
                .build(),
        )
        .attribution(person())
        .evidence(EvidenceClass::Exact)
        .build()
        .unwrap();
    Claim::new(content)
}

pub(crate) fn assert_edit(claim: &Claim) -> EntityEdit {
    EntityEdit::new(
        claim.content().element(),
        vec![ClaimEdit::assert(claim.clone())],
    )
}

pub(crate) fn request(attribution: TrackedAttribution, edits: Vec<EntityEdit>) -> AppendRequest {
    AppendRequest::builder()
        .attribution(attribution)
        .edits(edits)
        .build()
}

/// A request that only edits the manifest, by `attribution`.
pub(crate) fn manifest_request(
    attribution: TrackedAttribution,
    edits: Vec<ManifestEdit>,
) -> AppendRequest {
    AppendRequest::builder()
        .attribution(attribution)
        .edits(Vec::new())
        .manifest_edits(edits)
        .build()
}

/// A request by `person()` asserting `claims`.
pub(crate) fn assert_request(claims: &[Claim]) -> AppendRequest {
    request(person(), claims.iter().map(assert_edit).collect())
}

/// Canonical manifest bytes materialized in the project tree.
pub(crate) fn manifest_bytes(project: &Project) -> Option<Vec<u8>> {
    fs::read(project.root().join(ProjectFile::manifest_path())).ok()
}

/// The status evidence of a journal as typed reads: its analysis summary and every namespace summary in key order.
#[derive(Debug, PartialEq)]
pub(crate) struct StatusEvidence {
    /// Revision, selection and namespace counts.
    pub(crate) analysis: precision_journal::AnalysisSummary,
    /// Summary of each retained namespace, with its state and producing resources.
    pub(crate) namespaces: std::collections::BTreeMap<
        precision_claims::NamespaceId,
        precision_journal::NamespaceSummary,
    >,
}

impl StatusEvidence {
    /// Producing resources of each namespace that holds them.
    pub(crate) fn attestations(
        &self,
    ) -> std::collections::BTreeMap<
        precision_claims::NamespaceId,
        precision_resource_bounds::RunAttestation,
    > {
        self.namespaces
            .iter()
            .filter_map(|(namespace, summary)| {
                summary
                    .producing_resources
                    .clone()
                    .map(|attestation| (*namespace, attestation))
            })
            .collect()
    }
}

/// Reads the status evidence of `journal`, paging every namespace summary.
pub(crate) fn status_evidence(journal: &Journal<RedbStore>) -> StatusEvidence {
    const PAGE: usize = 64;
    let analysis = journal
        .analysis_summary()
        .unwrap()
        .continue_value()
        .expect("summary must complete");
    let mut namespaces = std::collections::BTreeMap::new();
    let mut after = None;
    loop {
        let page = journal
            .namespace_summaries_page(Some(analysis.revision), after, PAGE)
            .unwrap()
            .continue_value()
            .expect("summary page must complete")
            .items;
        after = page.last().map(|summary| summary.namespace);
        let full = page.len() == PAGE;
        for summary in page {
            namespaces.insert(summary.namespace, summary);
        }
        if !full {
            break;
        }
    }
    StatusEvidence {
        analysis,
        namespaces,
    }
}
