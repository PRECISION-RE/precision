use std::fmt;
use std::io;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use precision_attribution::{AttributionRecord, AuthorName, ClientName, TrackedAttribution};
use precision_bounded_text::TextValueError;
use precision_clock::Clock;
use precision_journal::{
    AppendOutcome, Journal, JournalError, OpeningCheckpoint, PreparedFamilyIsolation, RevisionName,
};
use precision_no_follow::LookError;
use precision_project_format::constants::{MANIFEST_FILE_NAME, PROJECT_DIRECTORY};
use precision_project_format::{
    FileChange, FileChangeError, HeldFileWait, ProjectManifest, TreeReader, change_file_over,
};
use precision_store::{OpenError, Store};
use precision_version_control::{Capability, RevisionId, VersionControl};

use super::received::{local_state, refuse_linked_tree, refuse_tracked_state};
use crate::constants::{EXTERNAL_CLIENT, STORE_FILE_NAME};
use crate::error::ProjectError;
use crate::open::{
    MergeDriverOutcome, OpenAttempt, OpenOptions, OpenOutcome, OpenReport,
    PreparedProjectIsolations, RefusedStore, RejectedNote, ReviewEvidenceIssue,
};

/// A tentative opening whose publication waits for the enclosing session, a stop, or the refusal of the opening.
type Prepared<'workspace, Opened> =
    Result<ControlFlow<(), (Opened, PreparedProjectIsolations<'workspace>)>, ProjectError>;

/// A project open for writing: its journal, its tree and its version control, kept in line.
///
/// Appends and checkpoints are serialised by one writer lock, so a checkpoint always covers a tree no edit is
/// changing.
pub struct Project<S: Store, V: VersionControl> {
    pub(super) root: PathBuf,
    pub(super) journal: Journal<S>,
    pub(super) version_control: V,
    pub(super) options: OpenOptions,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) last_change: Mutex<Option<Instant>>,
    pub(super) writing: Mutex<()>,
    #[cfg(feature = "fault-injection")]
    pub(crate) cuts: Arc<dyn precision_cut_points::CutHook>,
}

// The one builder of this block, `open_on_for_versions`, exists only with the feature.
#[cfg_attr(feature = "fault-injection", bon::bon)]
impl<S: Store, V: VersionControl> Project<S, V> {
    /// Opens the project at `root` for writing.
    ///
    /// The store is opened first: when another process holds it, the result is
    /// [`OpenOutcome::AlreadyOpen`], a value and not an error, so a direct command can become a client of the
    /// process that holds the project. Otherwise the parts are brought in line before the project is returned:
    /// the journal replays what a crash left pending, a half-done checkpoint is finished or dropped, and changes
    /// made to the tree outside the project are imported as one entry of the client `vcs-external`.
    /// A nested source stop returns `ControlFlow::Break` without an open project.
    /// The supplied memory and checkpoint govern catalogue verification.
    ///
    /// # Errors
    ///
    /// [`ProjectError`] when the directory is not a project and `options` do not create one, when a part cannot
    /// be recovered, or when a file cannot be read.
    pub fn open<A>(
        root: &Path,
        version_control: V,
        options: OpenOptions,
        memory: &precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), OpenOutcome<S, V>>, ProjectError>
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        Self::open_with_checkpoint(
            root,
            version_control,
            options,
            memory,
            &OpeningCheckpoint::journal(checkpoint),
        )
    }

    /// Opens the project for writing with the original opening checkpoint.
    ///
    /// # Errors
    /// The original checkpoint, store, resource or recovery refusal.
    pub fn open_with_checkpoint<A>(
        root: &Path,
        version_control: V,
        options: OpenOptions,
        memory: &precision_resource_bounds::ScopedMemory<'_, A>,
        opening: &OpeningCheckpoint<'_>,
    ) -> Result<ControlFlow<(), OpenOutcome<S, V>>, ProjectError>
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let checked = opening.check();
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let state = local_state(root, &version_control)?;
        match S::open(&state.join(STORE_FILE_NAME)) {
            Ok(store) => Self::accept_project_open(Self::prepare_judged(
                root,
                store,
                version_control,
                options,
                memory,
                opening,
            )?),
            Err(OpenError::AlreadyOpen) => Ok(ControlFlow::Continue(OpenOutcome::AlreadyOpen)),
            Err(error) => Err(error.into()),
        }
    }

    /// Opens the project at `root` like [`Project::open`], but keeps a store this build refuses instead of dropping it.
    ///
    /// The store is opened first and its derived layout is checked without a write. A layout refusal the lift remedies
    /// is returned with the store still held, so a process that serves the store can report the refusal, lift it on
    /// the operator's decision and open the project over the same store. Every other failure is an error, as with
    /// [`Project::open`].
    /// A nested source stop returns `ControlFlow::Break` without an open project.
    /// The supplied memory and checkpoint govern catalogue verification.
    ///
    /// # Errors
    ///
    /// The errors of [`Project::open`], other than the refusals this method returns as [`OpenAttempt::Refused`].
    pub fn open_or_hold<A>(
        root: &Path,
        version_control: V,
        options: OpenOptions,
        memory: &precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), OpenAttempt<S, V>>, ProjectError>
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        let ControlFlow::Continue((attempt, prepared)) =
            Self::prepare_open_or_hold(root, version_control, options, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if let OpenAttempt::Opened(OpenOutcome::Opened { project, .. }) = &attempt {
            prepared.publish(project.journal())?;
        }
        Ok(ControlFlow::Continue(attempt))
    }

    /// Opens or holds the store while carrying isolation candidates through session admission.
    ///
    /// # Errors
    /// The same typed preparation and store failures as opening or holding a store.
    pub fn prepare_open_or_hold<'workspace, A>(
        root: &Path,
        version_control: V,
        options: OpenOptions,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Prepared<'workspace, OpenAttempt<S, V>>
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        Self::prepare_open_or_hold_with_checkpoint(
            root,
            version_control,
            options,
            memory,
            &OpeningCheckpoint::journal(checkpoint),
        )
    }

    /// Prepares the tentative project with the original opening checkpoint.
    ///
    /// # Errors
    /// The original store, source, resource or recovery refusal.
    pub fn prepare_open_or_hold_with_checkpoint<'workspace, A>(
        root: &Path,
        version_control: V,
        options: OpenOptions,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        opening: &OpeningCheckpoint<'_>,
    ) -> Prepared<'workspace, OpenAttempt<S, V>>
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        let checkpoint = &|| opening.check();
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let checked = checkpoint();
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let state = local_state(root, &version_control)?;
        let store = match S::open(&state.join(STORE_FILE_NAME)) {
            Ok(store) => store,
            Err(OpenError::AlreadyOpen) => {
                return Ok(ControlFlow::Continue((
                    OpenAttempt::Opened(OpenOutcome::AlreadyOpen),
                    PreparedProjectIsolations::default(),
                )));
            }
            Err(error) => return Err(error.into()),
        };
        match Journal::check_store_layout_in(&store, memory, checkpoint) {
            Ok(ControlFlow::Continue(_)) => {}
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(refusal) if refusal.is_store_layout_refusal() => {
                return Ok(ControlFlow::Continue((
                    OpenAttempt::Refused(RefusedStore::new(store, refusal, options)),
                    PreparedProjectIsolations::default(),
                )));
            }
            Err(other) => return Err(other.into()),
        }
        Ok(
            Self::prepare_judged(root, store, version_control, options, memory, opening)?
                .map_continue(|(outcome, prepared)| (OpenAttempt::Opened(outcome), prepared)),
        )
    }

    /// Opens the project at `root` on a store the caller already opened.
    /// A nested source stop returns `ControlFlow::Break` without an open project.
    /// The supplied memory and checkpoint govern catalogue verification.
    ///
    /// # Errors
    ///
    /// The errors of [`Project::open`].
    pub fn open_on<A>(
        root: &Path,
        store: S,
        version_control: V,
        options: OpenOptions,
        memory: &precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), OpenOutcome<S, V>>, ProjectError>
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        Self::accept_project_open(Self::prepare_open_on(
            root,
            store,
            version_control,
            options,
            memory,
            checkpoint,
        )?)
    }

    /// Opens on an already held store with publication deferred to the enclosing session.
    ///
    /// # Errors
    /// The original schema, admission, recovery and backend failures.
    pub fn prepare_open_on<'workspace, A>(
        root: &Path,
        store: S,
        version_control: V,
        options: OpenOptions,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Prepared<'workspace, OpenOutcome<S, V>>
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        Self::prepare_open_on_with_checkpoint(
            root,
            store,
            version_control,
            options,
            memory,
            &OpeningCheckpoint::journal(checkpoint),
        )
    }

    /// Prepares a project on the held store under the original opening checkpoint.
    ///
    /// # Errors
    /// The original schema, source, resource or recovery refusal.
    pub fn prepare_open_on_with_checkpoint<'workspace, A>(
        root: &Path,
        store: S,
        version_control: V,
        options: OpenOptions,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &OpeningCheckpoint<'_>,
    ) -> Prepared<'workspace, OpenOutcome<S, V>>
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // A store held since before is opened over what the repositories hold by now.
        refuse_tracked_state(root, &version_control)?;
        Self::prepare_judged(root, store, version_control, options, memory, checkpoint)
    }

    /// [`Self::prepare_open_on_with_checkpoint`] once the local state has been judged.
    fn prepare_judged<'workspace, A>(
        root: &Path,
        store: S,
        version_control: V,
        options: OpenOptions,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &OpeningCheckpoint<'_>,
    ) -> Prepared<'workspace, OpenOutcome<S, V>>
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // Refused at its opening, before anything of the tree is read or written.
        refuse_linked_tree(root)?;
        let ControlFlow::Continue((journal, opening)) = Journal::prepare_open_with_checkpoint(
            store,
            root,
            *options.bounds(),
            options.clock(),
            memory,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Self::finish_open(
            root,
            journal,
            version_control,
            options,
            memory,
            checkpoint,
            opening,
        )
    }

    fn accept_project_open(
        opened: ControlFlow<(), (OpenOutcome<S, V>, PreparedProjectIsolations<'_>)>,
    ) -> Result<ControlFlow<(), OpenOutcome<S, V>>, ProjectError> {
        let ControlFlow::Continue((outcome, prepared)) = opened else {
            return Ok(ControlFlow::Break(()));
        };
        if let OpenOutcome::Opened { project, .. } = &outcome {
            prepared.publish(project.journal())?;
        }
        Ok(ControlFlow::Continue(outcome))
    }

    /// Qualify public opening and recovery under an explicit forward release target.
    /// A nested source stop returns `ControlFlow::Break` without an open project.
    /// The supplied memory and checkpoint govern catalogue verification.
    ///
    /// # Errors
    /// The same typed schema, canonical and recovery refusals as normal opening.
    #[cfg(feature = "fault-injection")]
    #[builder]
    pub fn open_on_for_versions<A>(
        root: &Path,
        store: S,
        version_control: V,
        options: OpenOptions,
        schema_version: &precision_journal::StoreSchemaVersion,
        format_version: precision_project_format::FormatVersion,
        memory: &precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), OpenOutcome<S, V>>, ProjectError>
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue((journal, opening)) = Journal::prepare_open_for_versions()
            .store(store)
            .root(root)
            .bounds(*options.bounds())
            .clock(options.clock())
            .schema_version(schema_version)
            .format_version(format_version)
            .memory(memory)
            .checkpoint(checkpoint)
            .call()?
        else {
            return Ok(ControlFlow::Break(()));
        };
        Self::accept_project_open(Self::finish_open(
            root,
            journal,
            version_control,
            options,
            memory,
            &OpeningCheckpoint::journal(checkpoint),
            opening,
        )?)
    }

    /// Ensures the merge driver of the repository when the options name its command and the version control declares
    /// the capability.
    ///
    /// A registration that fails is an outcome: the project opens without the driver.
    fn register_merge_driver(
        version_control: &V,
        options: &OpenOptions,
    ) -> Option<MergeDriverOutcome> {
        match options.merge_driver_command() {
            Some(command) if version_control.capabilities().has(Capability::MergeDriver) => {
                Some(match version_control.ensure_merge_driver(command) {
                    Ok(registration) => MergeDriverOutcome::Registered(registration),
                    Err(cause) => MergeDriverOutcome::Failed(cause.into()),
                })
            }
            _ => None,
        }
    }

    fn finish_open<'workspace, A>(
        root: &Path,
        journal: Journal<S>,
        version_control: V,
        options: OpenOptions,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &OpeningCheckpoint<'_>,
        opening: Option<PreparedFamilyIsolation<'workspace>>,
    ) -> Prepared<'workspace, OpenOutcome<S, V>>
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        let checked = checkpoint.check();
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        let created = Self::ensure_manifest(root, &options, &journal)?;
        let merge_driver = Self::register_merge_driver(&version_control, &options);
        let clock = options.clock();
        let project = Self {
            root: root.to_path_buf(),
            journal,
            version_control,
            options,
            clock,
            last_change: Mutex::new(None),
            writing: Mutex::new(()),
            #[cfg(feature = "fault-injection")]
            cuts: Arc::new(precision_cut_points::NoCuts),
        };
        #[cfg(feature = "fault-injection")]
        let project = match project.options.cut_hook() {
            Some(hook) => project.with_cut_hook(hook),
            None => project,
        };
        let mut project = project;
        let ControlFlow::Continue((report, recovery)) =
            project.bring_in_line(created, merge_driver, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let checked = checkpoint.check();
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        Ok(ControlFlow::Continue((
            OpenOutcome::Opened {
                project: Box::new(project),
                report,
            },
            PreparedProjectIsolations { opening, recovery },
        )))
    }

    /// The same project consulting `hook` at its cut points, and its journal too.
    #[cfg(feature = "fault-injection")]
    #[must_use]
    pub fn with_cut_hook(mut self, hook: Arc<dyn precision_cut_points::CutHook>) -> Self {
        self.journal = self.journal.with_cut_hook(Arc::clone(&hook));
        self.cuts = hook;
        self
    }

    /// Root of the project.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The journal of the project.
    #[must_use]
    pub const fn journal(&self) -> &Journal<S> {
        &self.journal
    }

    /// The source of time of the project, shared by its idle interval and the deadlines of its operations.
    #[must_use]
    pub fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock)
    }

    /// Applies one resource policy to subsequent canonical queries, edits and checkpoints.
    /// Retained state keeps its exact identity and is admitted under this policy when consumed.
    #[must_use]
    pub fn with_bounds(mut self, bounds: precision_resource_bounds::ResourceBounds) -> Self {
        self.journal = self.journal.with_bounds(bounds);
        self.options = self.options.with_bounds(bounds);
        self
    }

    /// The version control of the project.
    #[must_use]
    pub const fn version_control(&self) -> &V {
        &self.version_control
    }

    /// The manifest as the journal holds it now.
    ///
    /// # Errors
    ///
    /// [`ProjectError::Journal`] when the manifest cannot be read from the journal.
    pub fn manifest(&self) -> Result<ProjectManifest, ProjectError> {
        Ok(self.journal.manifest()?)
    }

    /// Takes the lock of a mutex whose holder cannot leave the data it guards half written.
    pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The revision the branch is on, as the journal records it.
    pub(super) fn current_base(&self) -> Result<Option<RevisionName>, ProjectError> {
        Self::tip_name(&self.version_control)
    }

    /// Reads the tip again for each decision, including one made before ordinary replay can run.
    pub(super) fn tip_name(version_control: &V) -> Result<Option<RevisionName>, ProjectError> {
        version_control
            .tip()?
            .as_ref()
            .map(Self::revision_name)
            .transpose()
            .map_err(Into::into)
    }

    /// The journal's name for a revision.
    pub(super) fn revision_name(revision: &RevisionId) -> Result<RevisionName, TextValueError> {
        RevisionName::new(revision.as_str())
    }

    /// Writes the manifest of a new project when the directory has none and the options ask to create one.
    fn ensure_manifest(
        root: &Path,
        options: &OpenOptions,
        journal: &Journal<S>,
    ) -> Result<bool, ProjectError> {
        let path = precision_no_follow::hold(root, Self::manifest_relative())
            .map_err(Self::look_failure)?;
        // A crash between moving the manifest aside and publishing its replacement leaves
        // its name vacant. Only replay knows which of the versions it may restore or replace.
        if path.is_file() || journal.has_pending_manifest()? {
            return Ok(false);
        }
        if !options.create() {
            return Err(ProjectError::NotAProject {
                path: root.to_path_buf(),
            });
        }
        let bytes = ProjectManifest::builder().build().to_bytes()?;
        drop(path);
        let path = precision_no_follow::hold_for_writing(root, Self::manifest_relative())
            .map_err(Self::look_failure)?;
        // A manifest that appears meanwhile, or whose state cannot be read, is never written over.
        let change = change_file_over(
            &path,
            Some(&bytes),
            options.bounds(),
            &mut HeldFileWait::default(),
            |found| found.is_none(),
        )
        .map_err(|failure| ProjectError::Io {
            path: path.to_path_buf(),
            source: match failure {
                FileChangeError::Change(source) => source,
                FileChangeError::Read(source) => io::Error::other(source),
            },
        })?;
        Ok(change == FileChange::Made)
    }

    fn manifest_relative() -> PathBuf {
        Path::new(PROJECT_DIRECTORY).join(MANIFEST_FILE_NAME)
    }

    fn look_failure(error: LookError) -> ProjectError {
        match error {
            LookError::Linked(refused) => ProjectError::Linked(refused),
            LookError::Io { path, source } => ProjectError::Io { path, source },
        }
    }

    /// Recovers the journal, finishes or drops a half-done checkpoint, and imports what changed outside.
    fn bring_in_line<'workspace, A>(
        &mut self,
        created: bool,
        merge_driver: Option<MergeDriverOutcome>,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &OpeningCheckpoint<'_>,
    ) -> Result<
        ControlFlow<(), (OpenReport, Option<PreparedFamilyIsolation<'workspace>>)>,
        ProjectError,
    >
    where
        A: precision_resource_bounds::ResourceAdmission<
                Error: Into<precision_journal::DerivedError>,
            > + ?Sized,
    {
        let current_base = self.current_base()?;
        let ControlFlow::Continue((recovery, isolation)) = self
            .journal
            .prepare_recovery_with_checkpoint(current_base.as_ref(), memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let checkpoint = self.recover_checkpoint()?;

        let import = TreeReader::new(self.options.bounds())
            .with_supported_format(self.journal.format_version())
            .read(&self.root)?;
        let ControlFlow::Continue(outcome) = self.journal.import_external(
            &import,
            self.current_base()?,
            self.external_attribution()?,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(migration) = self.journal.migrate_format(
            self.current_base()?,
            self.automatic_attribution(crate::constants::FORMAT_MIGRATION_CLIENT)?,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        self.note_change(migration);
        let review_evidence_issues = ReviewEvidenceIssue::collect(&import, self.options.bounds());
        let rejected = import
            .into_rejected()
            .into_iter()
            .map(RejectedNote::from)
            .collect();
        if self.journal.checkpointed_through()? < self.journal.last_sequence()? {
            *Self::lock(&self.last_change) = Some(self.clock.now());
        }
        Ok(ControlFlow::Continue((
            OpenReport::builder()
                .created(created)
                .recovery(recovery)
                .checkpoint(checkpoint)
                .import(outcome)
                .rejected(rejected)
                .review_evidence_issues(review_evidence_issues)
                .maybe_merge_driver(merge_driver)
                .build(),
            isolation,
        )))
    }

    /// The attribution of changes imported from outside the project.
    fn external_attribution(&self) -> Result<TrackedAttribution, ProjectError> {
        self.automatic_attribution(EXTERNAL_CLIENT)
    }

    fn automatic_attribution(&self, client: &str) -> Result<TrackedAttribution, ProjectError> {
        let name = |text: &str| -> Result<(ClientName, AuthorName), TextValueError> {
            Ok((ClientName::new(text)?, AuthorName::new(text)?))
        };
        let (client, author) = name(client)?;
        let record = AttributionRecord::builder()
            .client(client)
            .author(author)
            .build();
        Ok(self.options.tracking_level().project(&record))
    }

    /// Records that an edit happened now.
    pub(super) fn note_change(&self, outcome: AppendOutcome) {
        if matches!(outcome, AppendOutcome::Committed { .. }) {
            *Self::lock(&self.last_change) = Some(self.clock.now());
        }
    }
}

impl<S: Store, V: VersionControl> fmt::Debug for Project<S, V> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Project")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}
