//! A project, the API over it and the clients that call it in process.

use std::sync::Arc;

mod native_parts;
pub(crate) use native_parts::{
    attested_metadata_native_parts, attested_native_parts, counted_attested_native_parts,
    observed_attested_native_parts,
};
mod catalog_loss;
pub(crate) mod code_images;
pub(crate) mod evidence;
pub(crate) mod queries;
pub(crate) mod query_images;
pub(crate) use catalog_loss::discard_catalog;

use precision_binary_model::VirtualAddress;
use precision_claims::Element;
use precision_clock::{Clock, SystemClock};
pub(super) use precision_fixtures::survives;

use connectrpc::ErrorCode;
use connectrpc::client::ClientConfig;
use precision_api::{Api, AttributionHeaders};
use precision_attribution::AttributionRecord;
use precision_contract::precision::analysis::v1::{AnalysisServiceClient, LoadInputRequest};
use precision_contract::precision::annotation::v1::AnnotationServiceClient;
use precision_contract::precision::location::v1::{ElementRef, ImageStage};
use precision_contract::precision::operation::v1::TaskServiceClient;
use precision_contract::precision::project::v1::ProjectServiceClient;
use precision_decoder_iced_x86::IcedDecoder;
use precision_decoder_yaxpeax_x86::YaxpeaxDecoder;
use precision_fixtures::{ProjectDirectory, SMALL_IMAGE_TEXT_ADDRESS};
use precision_loader_object::ObjectLoader;
use precision_operations::{AnalysisParts, Operations, OperationsConfig};
use precision_project::{OpenAuthority, OpenOptions, OpenOutcome, Project};
use precision_store_redb::RedbStore;
use precision_transport::LocalTransport;
use precision_version_control::CommitIdentity;
use precision_version_control_gix::GixVersionControl;

pub(crate) use precision_fixtures::{human, llm};

pub(crate) type TestApi = Api<RedbStore, GixVersionControl>;

/// A project directory, the API over its project and a transport that calls the API in process.
pub(crate) struct Harness {
    pub(crate) directory: ProjectDirectory,
    pub(crate) api: TestApi,
    pub(crate) transport: LocalTransport,
}

impl Harness {
    pub(crate) fn new() -> Self {
        Self::with_config(OperationsConfig::builder().build())
    }

    pub(crate) fn with_config(config: OperationsConfig) -> Self {
        Self::with_parts(config, Self::default_parts())
    }

    /// Opens the actual project with the supplied compiled provider composition.
    pub(crate) fn with_parts(config: OperationsConfig, parts: AnalysisParts) -> Self {
        Self::open_directory(ProjectDirectory::new(), config, parts)
    }

    /// Opens the actual project with the supplied compiled provider composition, its time measured on `clock`.
    pub(crate) fn with_parts_on(
        config: OperationsConfig,
        parts: AnalysisParts,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self::open_directory_on(ProjectDirectory::new(), config, parts, clock)
    }

    /// Reopens the persisted project with a new operations policy.
    pub(crate) fn reopened_with_config(self, config: OperationsConfig) -> Self {
        self.reopened_with_parts(config, Self::default_parts())
    }

    /// Reopens the persisted project with a new operations policy, its time measured on `clock`.
    pub(crate) fn reopened_with_config_on(
        self,
        config: OperationsConfig,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self::open_directory_on(self.into_directory(), config, Self::default_parts(), clock)
    }

    /// Reopens persisted state under the supplied compiled provider composition.
    pub(crate) fn reopened_with_parts(
        self,
        config: OperationsConfig,
        parts: AnalysisParts,
    ) -> Self {
        Self::open_directory(self.into_directory(), config, parts)
    }

    /// Releases the API, transport and store before inspecting persisted state.
    pub(crate) fn into_directory(self) -> ProjectDirectory {
        let Self {
            directory,
            api,
            transport,
        } = self;
        drop(transport);
        drop(api);
        directory
    }

    fn default_parts() -> AnalysisParts {
        AnalysisParts::builder()
            .loader(Arc::new(ObjectLoader))
            .primary_decoder(Arc::new(IcedDecoder))
            .secondary_decoder(Arc::new(YaxpeaxDecoder))
            .msvc_metadata(Arc::new(precision_msvc_pelite::PeliteMsvcMetadata))
            .build()
    }

    pub(crate) fn open_directory(
        directory: ProjectDirectory,
        config: OperationsConfig,
        parts: AnalysisParts,
    ) -> Self {
        Self::open_directory_on(directory, config, parts, Arc::new(SystemClock))
    }

    /// Opens the project of `directory` with its time measured on `clock`.
    pub(crate) fn open_directory_on(
        directory: ProjectDirectory,
        config: OperationsConfig,
        parts: AnalysisParts,
        clock: Arc<dyn Clock>,
    ) -> Self {
        static TEST_LOGGING: std::sync::Once = std::sync::Once::new();
        TEST_LOGGING.call_once(|| {
            tracing_subscriber::fmt()
                .with_max_level(tracing::Level::ERROR)
                .with_ansi(false)
                .with_test_writer()
                .try_init()
                .expect("API test error logging initializes once");
        });
        let options = OpenOptions::builder()
            .create(true)
            .bounds(*config.bounds())
            .identity(CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap())
            .clock(clock)
            .build();
        let connector = GixVersionControl::open(directory.root()).unwrap();
        let authority = OpenAuthority::new(&options)
            .unwrap()
            .continue_value()
            .expect("test opening authority prepared");
        let memory = authority.memory();
        let std::ops::ControlFlow::Continue(OpenOutcome::Opened { project, .. }) =
            Project::<RedbStore, GixVersionControl>::open(
                directory.root(),
                connector,
                options,
                &memory,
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
        let operations = Arc::new(operations);
        let api = Api::new(operations);
        let transport = LocalTransport::in_process(api.service());
        Self {
            directory,
            api,
            transport,
        }
    }

    /// The client configuration of a client that states `who` in the headers of its requests.
    pub(crate) fn config(who: &AttributionRecord) -> ClientConfig {
        let mut config = Self::anonymous_config();
        for (name, value) in AttributionHeaders::write(who).unwrap() {
            config = config.with_default_header(name, value);
        }
        config
    }

    /// The client configuration of a client that states nothing about itself.
    pub(crate) fn anonymous_config() -> ClientConfig {
        ClientConfig::new("http://localhost".parse().unwrap())
    }

    pub(crate) fn analysis(
        &self,
        who: &AttributionRecord,
    ) -> AnalysisServiceClient<LocalTransport> {
        AnalysisServiceClient::new(self.transport.clone(), Self::config(who))
    }

    pub(crate) fn annotation(
        &self,
        who: &AttributionRecord,
    ) -> AnnotationServiceClient<LocalTransport> {
        AnnotationServiceClient::new(self.transport.clone(), Self::config(who))
    }

    pub(crate) fn project(&self) -> ProjectServiceClient<LocalTransport> {
        ProjectServiceClient::new(self.transport.clone(), Self::anonymous_config())
    }

    pub(crate) fn tasks(&self) -> TaskServiceClient<LocalTransport> {
        TaskServiceClient::new(self.transport.clone(), Self::anonymous_config())
    }

    /// Loads the small image through the API as `who` and returns the identity of the input as text.
    pub(crate) async fn load_small_image(&self, who: &AttributionRecord) -> String {
        let (path, _) = self.directory.write_small_image("small.exe");
        let response = self
            .analysis(who)
            .load_input(LoadInputRequest {
                path: path.to_str().unwrap().to_owned(),
                ..LoadInputRequest::default()
            })
            .await
            .unwrap();
        response.into_owned().input
    }
}

/// A wire reference to the first byte of the code of the small image.
pub(crate) fn code_reference(input: &str) -> ElementRef {
    reference(input, SMALL_IMAGE_TEXT_ADDRESS)
}

/// A wire reference to the virtual address `address` of the input.
pub(crate) fn reference(input: &str, address: u64) -> ElementRef {
    ElementRef {
        input: input.to_owned(),
        stage: ImageStage::IMAGE_STAGE_RUNTIME_IMAGE.into(),
        address,
        ..ElementRef::default()
    }
}

/// The error code of a failed call.
pub(crate) fn code_of<T>(result: Result<T, connectrpc::ConnectError>) -> ErrorCode {
    result.err().expect("the call must fail").code
}

pub(super) fn address(value: u64) -> VirtualAddress {
    VirtualAddress::new(value)
}

pub(super) fn mapping_claim(
    element: Element,
    value: precision_claims::FactValue,
    source: precision_claims::SourceClass,
) -> precision_claims::Claim {
    use precision_claims::{
        Claim, ClaimContent, EvidenceClass, Producer, ProducerName, ProducerVersion,
    };
    let who = crate::support::human("test", "author");
    Claim::new(
        ClaimContent::builder()
            .bounds(&precision_resource_bounds::ResourceBounds::default())
            .element(element)
            .value(value)
            .source(source)
            .producer(
                Producer::builder()
                    .name(ProducerName::new("test").unwrap())
                    .version(ProducerVersion::new("1").unwrap())
                    .build(),
            )
            .attribution(precision_attribution::TrackingLevel::Complete.project(&who))
            .evidence(EvidenceClass::Exact)
            .build()
            .unwrap(),
    )
}

pub(super) fn assertions(
    start: precision_binary_model::StageAddress,
) -> Vec<(precision_claims::FactValue, serde_json::Value)> {
    use precision_binary_model::{BitCount, ByteCount, ElementCount, StageRange};
    use precision_claims::*;
    use serde_json::json;
    let range = StageRange::new(start, 8).unwrap();
    let targets = SetAssertion::builder()
        .members([start].into())
        .extent(SetExtent::Closed)
        .build();
    vec![
        (
            FactValue::DataType {
                assertion: DataTypeAssertion::Size {
                    bits: BitCount::new(u64::MAX),
                },
            },
            json!({"dataType":{"size":u64::MAX.to_string()}}),
        ),
        (
            FactValue::Prototype {
                assertion: PrototypeAssertion::ParameterCount {
                    count: ElementCount::new(0),
                },
            },
            json!({"prototype":{"parameterCount":"0"}}),
        ),
        (
            FactValue::CallingConvention {
                assertion: ConventionAssertion::Label {
                    name: precision_abi::CallingConventionName::new("__fastcall").unwrap(),
                },
            },
            json!({"callingConvention":{"label":"__fastcall"}}),
        ),
        (
            FactValue::SwitchLayout {
                layout: SwitchLayout::builder()
                    .storage(range)
                    .entry_size(ByteCount::new(4))
                    .encoding(SwitchEntryEncoding::Relative { base: start })
                    .build()
                    .unwrap(),
            },
            json!({"switchLayout":{"storage":{"start":{"stage":stage_name(start),"address":start.get().to_string()},"length":"8"},"entrySize":"4","relativeBase":{"stage":stage_name(start),"address":start.get().to_string()}}}),
        ),
        (
            FactValue::SwitchTargets {
                targets: targets.clone(),
            },
            json!({"switchTargets":{"members":[{"stage":stage_name(start),"address":start.get().to_string()}],"extent":"SET_EXTENT_CLOSED"}}),
        ),
        (
            FactValue::CallTargets { targets },
            json!({"callTargets":{"members":[{"stage":stage_name(start),"address":start.get().to_string()}],"extent":"SET_EXTENT_CLOSED"}}),
        ),
        (
            FactValue::CrossReferences {
                assertion: ReferenceAssertion::builder()
                    .reference(
                        CrossReference::builder()
                            .target(start)
                            .kind(CrossReferenceKind::Data)
                            .build(),
                    )
                    .membership(Membership::Excluded)
                    .build(),
            },
            json!({"crossReference":{"kind":"CROSS_REFERENCE_KIND_DATA","target":{"stage":stage_name(start),"address":start.get().to_string()},"membership":"REFERENCE_MEMBERSHIP_EXCLUDED"}}),
        ),
        (
            FactValue::Name {
                name: SymbolName::new("namespace::名").unwrap(),
                role: NameRole::Alias,
            },
            json!({"name":{"name":"namespace::名","role":"NAME_ROLE_ALIAS"}}),
        ),
        (
            FactValue::Comment {
                text: CommentText::new("first\nsecond").unwrap(),
            },
            json!({"comment":"first\nsecond"}),
        ),
        (
            FactValue::FunctionBoundaries {
                body: FunctionBody::new(vec![range]).unwrap(),
            },
            json!({"functionBoundaries":{"ranges":[{"start":{"stage":stage_name(start),"address":start.get().to_string()},"length":"8"}]}}),
        ),
        (
            FactValue::NoReturn {
                behavior: ReturnBehavior::DoesNotReturn,
            },
            json!({"noReturn":"RETURN_BEHAVIOR_DOES_NOT_RETURN"}),
        ),
    ]
}

pub(super) const fn stage_name(start: precision_binary_model::StageAddress) -> &'static str {
    use precision_binary_model::StageAddress;
    match start {
        StageAddress::FileImage(_) => "IMAGE_STAGE_FILE_IMAGE",
        StageAddress::RuntimeImage(_) => "IMAGE_STAGE_RUNTIME_IMAGE",
    }
}

/// Complete status of the operations as the API tests compare it: the journal's catalogue and producing evidence,
/// the claim owners and every session observation.
pub(crate) struct Status {
    pub(crate) revision: precision_journal::AnalysisRevision,
    pub(crate) selected: Vec<precision_claims::SelectedAnalysis>,
    pub(crate) catalog: precision_journal::DerivedCatalog,
    pub(crate) attestations: std::collections::BTreeMap<
        precision_claims::NamespaceId,
        precision_resource_bounds::RunAttestation,
    >,
    pub(crate) owners: std::collections::BTreeMap<
        precision_claims::ClaimId,
        std::collections::BTreeSet<precision_claims::NamespaceId>,
    >,
    pub(crate) invocations: Vec<precision_operations::InvocationObservation>,
}

/// Reads the complete status of `operations`; every session observation is in one page of the bounded listing.
pub(crate) fn status_of<S, V>(operations: &precision_operations::Operations<S, V>) -> Status
where
    S: precision_store::Store,
    V: precision_version_control::VersionControl,
{
    const OBSERVATION_LIMIT: usize = 1_000;
    let retained = operations
        .project()
        .journal()
        .complete_analysis_status_for_tests()
        .unwrap()
        .continue_value()
        .expect("test operation completed");
    let snapshot = retained.arbitration;
    Status {
        revision: snapshot.revision(),
        selected: snapshot.manifest().selected_analysis().to_vec(),
        catalog: snapshot.complete_catalog_for_tests().clone(),
        attestations: retained.attestations,
        owners: snapshot
            .claim_owners()
            .unwrap()
            .continue_value()
            .expect("test owner scan completed"),
        invocations: operations
            .invocations_page(None, None, OBSERVATION_LIMIT)
            .unwrap()
            .continue_value()
            .expect("test operation completed")
            .items,
    }
}
