use std::fs;
use std::io::Write;

use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, TrackedAttribution, TrackingLevel,
};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, Element, EvidenceClass, FactValue, NameRole, Producer, ProducerName,
    ProducerVersion, SourceClass, SymbolName,
};
use precision_journal::{ClaimEdit, EntityEdit};
use precision_project::{OpenAuthority, OpenOptions, OpenOutcome, Project};
use precision_project_format::constants::LOCAL_STATE_DIRECTORY;
use precision_store_redb::RedbStore;
use precision_version_control::CommitIdentity;
use precision_version_control_gix::{GixVersionControl, RepositorySetup};

use super::constants::FIRST_ADDRESS;

type BenchProject = Project<RedbStore, GixVersionControl>;

/// A directory holding a git repository with a local identity and signing turned off.
pub(crate) struct Fixture {
    directory: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        drop(
            GixVersionControl::initialize(
                directory.path(),
                &RepositorySetup::new("precision merge-driver", LOCAL_STATE_DIRECTORY),
            )
            .unwrap(),
        );
        let mut config = fs::OpenOptions::new()
            .append(true)
            .open(directory.path().join(".git").join("config"))
            .unwrap();
        writeln!(
            config,
            "[user]\n\tname = Bench Person\n\temail = bench@example.test\n[commit]\n\tgpgsign = false"
        )
        .unwrap();
        Self { directory }
    }

    /// Open the disposable repository as a project.
    pub(crate) fn open(&self) -> Box<BenchProject> {
        let options = OpenOptions::builder()
            .create(true)
            .identity(CommitIdentity::new("Bench Person", "bench@example.test").unwrap())
            .build();
        let connector = GixVersionControl::open(self.directory.path()).unwrap();
        let authority = OpenAuthority::new(&options)
            .unwrap()
            .continue_value()
            .expect("bench opening authority prepared");
        let memory = authority.memory();
        let std::ops::ControlFlow::Continue(OpenOutcome::Opened { project, .. }) =
            BenchProject::open(self.directory.path(), connector, options, &memory, &|| {
                authority.checkpoint()
            })
            .unwrap()
        else {
            panic!("the bench project must open");
        };
        project
    }

    /// A project holding `count` claims that no checkpoint covers.
    pub(crate) fn populated(count: usize) -> (Self, Box<BenchProject>) {
        let fixture = Self::new();
        let project = fixture.open();
        let who: TrackedAttribution = TrackingLevel::Complete.project(
            &AttributionRecord::builder()
                .client(ClientName::new("bench").unwrap())
                .author(AuthorName::new("bencher").unwrap())
                .build(),
        );
        let input = InputIdentity::of_content(b"the benched image");
        let edits: Vec<EntityEdit> = (0..count)
            .map(|index| {
                let claim = name_claim(input, FIRST_ADDRESS + index as u64, &who);
                EntityEdit::new(claim.content().element(), vec![ClaimEdit::assert(claim)])
            })
            .collect();
        assert!(
            project.append(who, edits).unwrap().is_continue(),
            "the bench appends its claims"
        );
        (fixture, project)
    }
}

fn name_claim(input: InputIdentity, address: u64, who: &TrackedAttribution) -> Claim {
    let content = ClaimContent::builder()
        .bounds(&precision_resource_bounds::ResourceBounds::default())
        .element(Element::new(
            input,
            StageAddress::RuntimeImage(VirtualAddress::new(address)),
        ))
        .value(FactValue::Name {
            name: SymbolName::new(format!("sub_{address:08x}")).unwrap(),
            role: NameRole::Primary,
        })
        .source(SourceClass::AnalysisHeuristic)
        .producer(
            Producer::builder()
                .name(ProducerName::new("bench").unwrap())
                .version(ProducerVersion::new("1.0.0").unwrap())
                .build(),
        )
        .attribution(who.clone())
        .evidence(EvidenceClass::Exact)
        .build()
        .unwrap();
    Claim::new(content)
}
