//! A project directory, the connectors and the attribution records the tests use.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::Element;
use precision_clock::{Clock, SystemClock};
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_fixtures::{
    ProjectDirectory, SMALL_IMAGE_CODE, SMALL_IMAGE_RAW_SECTION_BYTES, SMALL_IMAGE_TEXT_ADDRESS,
};
use precision_loader_object::ObjectLoader;
use precision_operations::{AnalysisParts, Operations, OperationsConfig};
use precision_project::{OpenAuthority, OpenOptions, OpenOutcome, Project};
use precision_store_redb::RedbStore;
use precision_version_control::CommitIdentity;
use precision_version_control_gix::GixVersionControl;

pub(crate) use precision_fixtures::{human, llm};

pub(crate) type TestOperations = Operations<RedbStore, GixVersionControl>;

/// The code of the small image.
pub(crate) const CODE: [u8; 5] = SMALL_IMAGE_CODE;

/// Bytes the code section holds in the file.
pub(crate) const RAW_SECTION_BYTES: u64 = SMALL_IMAGE_RAW_SECTION_BYTES;

/// A page that holds the whole disassembly of the small image.
pub(crate) const PAGE_LINES: usize = 1000;

/// A page that holds a few instructions of it.
pub(crate) const SMALL_PAGE_LINES: usize = 7;

/// A project directory with the connectors set up for the operations.
pub(crate) struct Workspace {
    directory: ProjectDirectory,
}

impl Workspace {
    pub(crate) fn new() -> Self {
        Self {
            directory: ProjectDirectory::new(),
        }
    }

    pub(crate) fn root(&self) -> &Path {
        self.directory.root()
    }

    /// Ask the independent Git oracle about the committed project, including its evidence files.
    pub(crate) fn git(&self, arguments: &[&str]) -> String {
        self.directory.git(arguments)
    }

    /// Opens the project and wraps it in operations with the default configuration.
    pub(crate) fn operations(&self) -> TestOperations {
        self.operations_with(OperationsConfig::builder().build())
    }

    pub(crate) fn operations_with(&self, config: OperationsConfig) -> TestOperations {
        self.operations_with_parts(config, parts())
    }

    pub(crate) fn operations_with_parts(
        &self,
        config: OperationsConfig,
        parts: AnalysisParts,
    ) -> TestOperations {
        self.operations_with_clock(config, parts, Arc::new(SystemClock))
    }

    /// Opens the project with its time measured on `clock`, wrapped in operations.
    pub(crate) fn operations_with_clock(
        &self,
        config: OperationsConfig,
        parts: AnalysisParts,
        clock: Arc<dyn Clock>,
    ) -> TestOperations {
        let options = OpenOptions::builder()
            .create(true)
            .identity(CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap())
            .clock(clock)
            .build();
        let authority = OpenAuthority::new(&options)
            .unwrap()
            .continue_value()
            .expect("the opening authority must be admitted");
        let connector = GixVersionControl::open(self.root()).unwrap();
        let std::ops::ControlFlow::Continue(OpenOutcome::Opened { project, .. }) =
            Project::<RedbStore, GixVersionControl>::open(
                self.root(),
                connector,
                options,
                &authority.memory(),
                &|| authority.checkpoint(),
            )
            .unwrap()
        else {
            panic!("the project must open");
        };
        let std::ops::ControlFlow::Continue(operations) = Operations::builder()
            .project(*project)
            .parts(parts)
            .config(config)
            .context(authority.context())
            .build()
            .unwrap()
        else {
            panic!("the operations construction stopped");
        };
        operations
    }

    /// Writes the small image with `code` in place of its code and returns its path and identity.
    pub(crate) fn write_image_with_code(
        &self,
        name: &str,
        code: &[u8],
    ) -> (PathBuf, InputIdentity) {
        let bytes = precision_fixtures::small_image_with_code(code);
        let path = self.root().join(name);
        std::fs::write(&path, &bytes).unwrap();
        (path, InputIdentity::of_content(&bytes))
    }

    /// Writes the small image in the project directory and returns its path and identity.
    pub(crate) fn write_image(&self, name: &str) -> (PathBuf, InputIdentity) {
        self.directory.write_small_image(name)
    }
}

pub(crate) fn parts() -> AnalysisParts {
    AnalysisParts::builder()
        .loader(Arc::new(ObjectLoader))
        .primary_decoder(Arc::new(IcedDecoder))
        .secondary_decoder(Arc::new(YaxpeaxDecoder))
        .build()
}

/// The element at the virtual address `address` of `input`.
pub(crate) fn element(input: InputIdentity, address: u64) -> Element {
    Element::new(
        input,
        StageAddress::RuntimeImage(VirtualAddress::new(address)),
    )
}

/// The virtual address of the first byte of the code of the small image.
pub(crate) const fn code_address() -> u64 {
    SMALL_IMAGE_TEXT_ADDRESS
}

/// Complete status of the operations as the tests read it: the whole catalogue of the journal's test-support read,
/// the producing evidence and every session observation.
#[derive(Debug)]
pub(crate) struct CompleteStatus {
    pub(crate) revision: precision_journal::AnalysisRevision,
    pub(crate) selected: Vec<precision_claims::SelectedAnalysis>,
    pub(crate) catalog: precision_journal::DerivedCatalog,
    pub(crate) attestations: std::collections::BTreeMap<
        precision_claims::NamespaceId,
        precision_resource_bounds::RunAttestation,
    >,
    pub(crate) invocations: Vec<precision_operations::InvocationObservation>,
}

/// Reads the complete status of `operations`, paging its session observations.
///
/// # Errors
///
/// The refusals of the journal's complete read and of the observation pages.
pub(crate) fn complete_status<
    S: precision_store::Store,
    V: precision_version_control::VersionControl,
>(
    operations: &precision_operations::Operations<S, V>,
) -> Result<CompleteStatus, precision_operations::OperationError> {
    const PAGE: usize = 64;
    let retained = operations
        .project()
        .journal()
        .complete_analysis_status_for_tests()?
        .continue_value()
        .expect("analysis status completed");
    let snapshot = retained.arbitration;
    let mut invocations = Vec::new();
    let mut after = None;
    let mut binding = None;
    loop {
        let page = operations
            .invocations_page(binding, after, PAGE)?
            .continue_value()
            .expect("invocation listing completed");
        binding = Some(page.binding);
        after = page.items.last().map(|observation| observation.namespace);
        let full = page.items.len() == PAGE;
        invocations.extend(page.items);
        if !full {
            break;
        }
    }
    Ok(CompleteStatus {
        revision: snapshot.revision(),
        selected: snapshot.manifest().selected_analysis().to_vec(),
        catalog: snapshot.complete_catalog_for_tests().clone(),
        attestations: retained.attestations,
        invocations,
    })
}
