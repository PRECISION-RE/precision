//! Builders shared by the integration tests of the project coordinator.

use std::fs;
use std::io::Write;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use precision_attribution::{
    AttributionRecord, AuthorName, ClientName, DecisionOrigin, LlmParticipation, ModelName,
    TrackedAttribution, TrackingLevel,
};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{
    Claim, ClaimContent, Combiner, EffectiveValue, Element, EvidenceClass, FactKey, FactKind,
    FactValue, KindPolicy, NameRole, Policy, PrimaryName, Producer, ProducerName, ProducerVersion,
    RankEntry, SourceClass, SymbolName,
};
use precision_journal::{ClaimEdit, EntityEdit};
use precision_project::{OpenOptions, OpenOutcome, OpenReport, Project, ProjectError};
use precision_project_format::constants::LOCAL_STATE_DIRECTORY;
use precision_resource_bounds::{ResourceBounds, ScopedMemory};
use precision_store_redb::RedbStore;
use precision_version_control::CommitIdentity;
use precision_version_control_gix::{GixVersionControl, RepositorySetup};

pub(crate) type TestProject = Project<RedbStore, GixVersionControl>;

/// Supplies the exact options' memory bounds to an opening without a test-specific checkpoint.
pub(crate) fn with_opening_memory<T>(
    options: OpenOptions,
    open: impl FnOnce(
        OpenOptions,
        &ScopedMemory<'_, ResourceBounds>,
    ) -> Result<ControlFlow<(), T>, ProjectError>,
) -> Result<ControlFlow<(), T>, ProjectError> {
    let bounds = *options.bounds();
    open(options, &ScopedMemory::new(&bounds))
}

pub(crate) fn expect_completed<T>(outcome: ControlFlow<(), T>) -> T {
    outcome
        .continue_value()
        .expect("the fixture did not request a projection stop")
}

/// A project directory holding a git repository with a local identity and signing turned off.
///
/// The workstation signs every commit through its global configuration, so every test repository turns signing
/// off in its own configuration.
pub(crate) struct Workspace {
    pub(crate) directory: tempfile::TempDir,
}

impl Workspace {
    pub(crate) fn new() -> Self {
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
            "[user]\n\tname = Test Person\n\temail = test@example.test\n[commit]\n\tgpgsign = false"
        )
        .unwrap();
        Self { directory }
    }

    pub(crate) fn root(&self) -> &Path {
        self.directory.path()
    }

    pub(crate) fn connector(&self) -> GixVersionControl {
        GixVersionControl::open(self.root()).unwrap()
    }

    /// Opens (creating when needed) the project and returns it with the report of the opening.
    pub(crate) fn open(&self) -> (Box<TestProject>, OpenReport) {
        Self::expect_opened(self.try_open(options()).unwrap())
    }

    pub(crate) fn try_open(
        &self,
        options: OpenOptions,
    ) -> Result<ControlFlow<(), OpenOutcome<RedbStore, GixVersionControl>>, ProjectError> {
        with_opening_memory(options, |options, memory| {
            TestProject::open(self.root(), self.connector(), options, memory, &|| Ok(()))
        })
    }

    pub(crate) fn expect_opened(
        outcome: std::ops::ControlFlow<(), OpenOutcome<RedbStore, GixVersionControl>>,
    ) -> (Box<TestProject>, OpenReport) {
        match outcome {
            std::ops::ControlFlow::Continue(OpenOutcome::Opened { project, report }) => {
                (project, report)
            }
            std::ops::ControlFlow::Continue(OpenOutcome::AlreadyOpen) => {
                panic!("the project must open")
            }
            std::ops::ControlFlow::Break(()) => panic!("the project opening stopped"),
        }
    }

    pub(crate) fn file_of(&self, address: u64) -> PathBuf {
        self.file_of_element(element(address))
    }

    pub(crate) fn file_of_element(&self, element: Element) -> PathBuf {
        precision_project_format::EntityPath::for_element(element)
            .relative_path()
            .split('/')
            .fold(self.root().to_path_buf(), |path, part| path.join(part))
    }

    pub(crate) fn git(&self, arguments: &[&str]) -> Output {
        Command::new("git")
            .args(arguments)
            .current_dir(self.root())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("the git executable must be available as the test oracle")
    }

    pub(crate) fn git_output(&self, arguments: &[&str]) -> String {
        let output = self.git(arguments);
        assert!(
            output.status.success(),
            "git {arguments:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// Asserts that git itself finds the repository sound.
    pub(crate) fn assert_sound(&self) {
        let fsck = self.git(&["fsck", "--full", "--strict"]);
        assert!(
            fsck.status.success(),
            "git fsck failed: {}{}",
            String::from_utf8_lossy(&fsck.stdout),
            String::from_utf8_lossy(&fsck.stderr)
        );
    }

    /// Asserts that git itself finds the repository sound and the working tree clean.
    pub(crate) fn assert_sound_and_clean(&self) {
        self.assert_sound();
        assert_eq!(self.git_output(&["status", "--porcelain"]), "");
    }

    /// The `Precision-` trailer lines of the last commit.
    pub(crate) fn trailers_of_last_commit(&self) -> Vec<String> {
        self.git_output(&["log", "-1", "--format=%B"])
            .lines()
            .filter(|line| line.starts_with("Precision-"))
            .map(str::to_owned)
            .collect()
    }
}

pub(crate) fn identity() -> CommitIdentity {
    CommitIdentity::new("Ada Lovelace", "ada@example.test").unwrap()
}

pub(crate) fn options() -> OpenOptions {
    OpenOptions::builder()
        .create(true)
        .identity(identity())
        .build()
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

/// The primary name the resolution gives `element`, `None` when it gives none.
pub(crate) fn primary_name_of(project: &TestProject, element: Element) -> Option<String> {
    let resolution = expect_completed(project.resolution().unwrap());
    let fact = resolution.fact(
        &FactKey::builder()
            .element(element)
            .kind(FactKind::Name)
            .build(),
    )?;
    match fact.value() {
        EffectiveValue::Name {
            primary: PrimaryName::Resolved { name },
            ..
        } => Some(name.name().as_str().to_owned()),
        _ => None,
    }
}

/// A policy whose names rank the analysis heuristics alone.
pub(crate) fn heuristics_first() -> Policy {
    Policy::builder()
        .names(
            KindPolicy::builder()
                .combiner(Combiner::PrimaryWithAliases)
                .ranking(vec![RankEntry::any(SourceClass::AnalysisHeuristic)])
                .build(),
        )
        .comments(Policy::default().base(FactKind::Comment).clone())
        .build()
        .unwrap()
}

/// Registers the input the tests analyse, by `who`.
pub(crate) fn analyse(project: &TestProject, who: &TrackedAttribution) {
    expect_completed(project.add_input(input(), who.clone()).unwrap());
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

pub(crate) fn attribution(client: &str, author: &str) -> TrackedAttribution {
    TrackingLevel::Complete.project(&record(client, author, None))
}

/// A claim of `source` naming the element at `address` of the input the tests analyse `name`.
pub(crate) fn name_claim(address: u64, name: &str, source: SourceClass) -> Claim {
    name_claim_on(input(), address, name, source)
}

/// A claim of `source` naming the element at `address` of `input` `name`.
pub(crate) fn name_claim_on(
    input: InputIdentity,
    address: u64,
    name: &str,
    source: SourceClass,
) -> Claim {
    name_claim_for(element_of(input, address), name, source)
}

/// A name assertion about an address or independent type subject.
pub(crate) fn name_claim_for(element: Element, name: &str, source: SourceClass) -> Claim {
    let content = ClaimContent::builder()
        .bounds(&precision_resource_bounds::ResourceBounds::default())
        .element(element)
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
        .attribution(attribution("cli", "operator"))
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

/// Appends an assertion of `claim` by `who`.
pub(crate) fn append_claim(project: &TestProject, claim: &Claim, who: &TrackedAttribution) {
    expect_completed(
        project
            .append(who.clone(), vec![assert_edit(claim)])
            .unwrap(),
    );
}

/// The tip of the branch as the connector reads it.
#[cfg(feature = "fault-injection")]
pub(crate) fn tip(workspace: &Workspace) -> Option<String> {
    use precision_version_control::VersionControl;

    workspace
        .connector()
        .tip()
        .unwrap()
        .map(|tip| tip.as_str().to_owned())
}
