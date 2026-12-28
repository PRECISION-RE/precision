use std::fmt;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};

use super::isolation_history::IsolationHistory;
use super::journal_instance_id::JournalInstanceId;
use super::opening_checkpoint::OpeningCheckpoint;
use super::prepared_family_isolation::PreparedFamilyIsolation;
use precision_clock::{Clock, SystemClock};
use precision_project_format::FormatVersion;
use precision_resource_bounds::{
    DetachedMemoryReservation, ResourceAdmission, ResourceBounds, ScopedMemory,
};
use precision_store::{Store, StoreRead, StoreWriter};
use triomphe::UniqueArc;

use crate::FamilyIsolation;
use crate::constants::{SCHEMA_KEY, STATE_TABLE};
use crate::derived::{DerivedError, IsolationBuffer, checked_checkpoint, projection_entry};
use crate::error::JournalError;
use crate::events::ChangeEvent;
use crate::schema::{
    DerivedDiscard, FamilyDescriptor, FamilyGeneration, FamilyState, LAYOUT_CONTROL_KEY,
    LAYOUT_SELECTOR_KEY, LayoutContent, LayoutControl, LayoutControlError, LayoutControlState,
    LayoutControlTag, LayoutDirectoryError, LayoutInventory, LayoutName, LayoutSelector,
    LayoutTable, RouteReview, StoreLayoutRefusal, StoreSchemaAdmission, StoreSchemaVersion,
    classify_layout, restamp_target,
};

/// The journal of attributed changes over a store and a project tree.
///
/// Every change is an entry appended to the store before any file of the tree changes; the files are then
/// materialized from the entry, and recovery replays what a crash left pending. Writes are serialised by one
/// sequencer, readers use snapshots of the store and never block the writer.
pub struct Journal<S: Store> {
    pub(super) store: S,
    pub(super) root: PathBuf,
    pub(super) bounds: ResourceBounds,
    pub(super) clock: Arc<dyn Clock>,
    pub(super) format_version: FormatVersion,
    schema_admission: StoreSchemaAdmission,
    pub(super) sequencer: Mutex<()>,
    isolations: Mutex<IsolationHistory>,
    pub(super) instance: JournalInstanceId,
    pub(super) partition_witness: crate::derived::PartitionWitness,
    pub(super) report_witness: Mutex<Option<super::native::ReportWitness>>,
    pub(super) unverified: Mutex<Option<crate::derived::OpeningOutcomes>>,
    subscribers: Mutex<Vec<Sender<ChangeEvent>>>,
    #[cfg(feature = "fault-injection")]
    pub(super) cuts: std::sync::Arc<dyn precision_cut_points::CutHook>,
}

/// Schema and tree format an open admits or writes.
struct ReleaseVersions<'version> {
    schema: &'version StoreSchemaVersion,
    format: FormatVersion,
}

/// Tentative journal with the isolation its enclosing output still has to accept.
type TentativeOpen<'workspace, Opened> = (Opened, Option<PreparedFamilyIsolation<'workspace>>);

/// Family generations with the descriptor each one stores, when it stores one.
type DescriptorRecords<'workspace, 'resources, A> = IsolationBuffer<
    'workspace,
    'resources,
    A,
    (
        FamilyGeneration,
        Option<Result<FamilyDescriptor, LayoutDirectoryError>>,
    ),
>;

#[cfg(feature = "fault-injection")]
#[bon::bon]
impl<S: Store> Journal<S> {
    /// Open the real migration path under an explicit qualification target.
    /// A nested source stop returns `ControlFlow::Break` without a journal.
    /// The supplied memory and checkpoint govern catalogue verification.
    ///
    /// # Errors
    /// Schema, retained-record and store refusals remain typed.
    #[builder]
    pub fn open_for_versions<A>(
        store: S,
        root: &Path,
        bounds: ResourceBounds,
        clock: Arc<dyn Clock>,
        schema_version: &StoreSchemaVersion,
        format_version: FormatVersion,
        memory: &precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<std::ops::ControlFlow<(), Self>, JournalError>
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        Self::accept_open(
            Self::prepare_open_for_versions()
                .store(store)
                .root(root)
                .bounds(bounds)
                .clock(clock)
                .schema_version(schema_version)
                .format_version(format_version)
                .memory(memory)
                .checkpoint(checkpoint)
                .call()?,
        )
    }

    /// Opens the explicit migration target while retaining pending ownership for the enclosing output.
    ///
    /// # Errors
    /// The original schema, source, admission or store refusal.
    #[builder]
    pub fn prepare_open_for_versions<'workspace, A>(
        store: S,
        root: &Path,
        bounds: ResourceBounds,
        clock: Arc<dyn Clock>,
        schema_version: &StoreSchemaVersion,
        format_version: FormatVersion,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), TentativeOpen<'workspace, Self>>, JournalError>
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        let versions = ReleaseVersions {
            schema: schema_version,
            format: format_version,
        };
        Self::open_for_release(
            store,
            root,
            bounds,
            clock,
            versions,
            memory,
            &OpeningCheckpoint::journal(checkpoint),
        )
    }
}

impl<S: Store> Journal<S> {
    /// Opens the journal on `store` for the project tree under `root`.
    /// A nested source stop returns `ControlFlow::Break` without a journal.
    /// The supplied memory and checkpoint govern catalogue verification.
    ///
    /// A new store gets the schema version written in it; a store written by a newer release is refused. Call
    /// [`Journal::recover`] before admitting any client.
    ///
    /// # Errors
    ///
    /// [`JournalError`] when the schema is refused or the store fails.
    pub fn open<A>(
        store: S,
        root: &Path,
        bounds: ResourceBounds,
        memory: &precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<std::ops::ControlFlow<(), Self>, JournalError>
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        Self::open_with_clock(
            store,
            root,
            bounds,
            Arc::new(SystemClock),
            memory,
            checkpoint,
        )
    }

    /// Opens the journal as [`Journal::open`], its deadlines measured on `clock`.
    /// A nested source stop returns `ControlFlow::Break` without a journal.
    /// The supplied memory and checkpoint govern catalogue verification.
    ///
    /// # Errors
    ///
    /// [`JournalError`] when the schema is refused or the store fails.
    pub fn open_with_clock<A>(
        store: S,
        root: &Path,
        bounds: ResourceBounds,
        clock: Arc<dyn Clock>,
        memory: &precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<std::ops::ControlFlow<(), Self>, JournalError>
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        Self::accept_open(Self::prepare_open_with_clock(
            store, root, bounds, clock, memory, checkpoint,
        )?)
    }

    /// Opens a tentative Journal and keeps any isolation pending through its enclosing output.
    ///
    /// # Errors
    /// The original schema, source, admission or store refusal.
    pub fn prepare_open_with_clock<'workspace, A>(
        store: S,
        root: &Path,
        bounds: ResourceBounds,
        clock: Arc<dyn Clock>,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), TentativeOpen<'workspace, Self>>, JournalError>
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        Self::prepare_open_with_checkpoint(
            store,
            root,
            bounds,
            clock,
            memory,
            &OpeningCheckpoint::journal(checkpoint),
        )
    }

    /// Opens a tentative journal with the original opening checkpoint.
    ///
    /// # Errors
    /// The original schema, source, admission or store refusal.
    pub fn prepare_open_with_checkpoint<'workspace, A>(
        store: S,
        root: &Path,
        bounds: ResourceBounds,
        clock: Arc<dyn Clock>,
        memory: &'workspace ScopedMemory<'_, A>,
        checkpoint: &OpeningCheckpoint<'_>,
    ) -> Result<ControlFlow<(), TentativeOpen<'workspace, Self>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        Self::open_for_release(
            store,
            root,
            bounds,
            clock,
            ReleaseVersions {
                schema: &StoreSchemaVersion::current(),
                format: FormatVersion::current(),
            },
            memory,
            checkpoint,
        )
    }

    fn open_for_release<'workspace, A>(
        store: S,
        root: &Path,
        bounds: ResourceBounds,
        clock: Arc<dyn Clock>,
        versions: ReleaseVersions<'_>,
        memory: &'workspace precision_resource_bounds::ScopedMemory<'_, A>,
        opening: &OpeningCheckpoint<'_>,
    ) -> Result<ControlFlow<(), TentativeOpen<'workspace, Self>>, JournalError>
    where
        A: precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    {
        let ReleaseVersions {
            schema: schema_version,
            format: format_version,
        } = versions;
        let checkpoint = &|| opening.check();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        checked?;
        let instance = JournalInstanceId::new()?;
        let ControlFlow::Continue(schema_admission) = Self::ensure_schema(
            &store,
            &bounds,
            schema_version,
            &format_version,
            memory,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if let StoreSchemaAdmission::Upgraded { from, discarded } = &schema_admission {
            tracing::warn!(
                %from,
                discarded_rows = discarded.rows(),
                ?discarded,
                "store schema upgraded; derived rows of the previous representation discarded"
            );
        }
        let journal = Self {
            store,
            root: root.to_path_buf(),
            bounds,
            clock,
            format_version,
            schema_admission,
            sequencer: Mutex::new(()),
            partition_witness: crate::derived::PartitionWitness::default(),
            report_witness: Mutex::new(None),
            isolations: Mutex::new(IsolationHistory::default()),
            instance,
            unverified: Mutex::new(None),
            subscribers: Mutex::new(Vec::new()),
            #[cfg(feature = "fault-injection")]
            cuts: std::sync::Arc::new(precision_cut_points::NoCuts),
        };
        let mut isolation = None;
        tracing::debug!("derived catalog admission started");
        let std::ops::ControlFlow::Continue(initialization) =
            journal.prepare_derived_catalog(memory, opening, &mut isolation)?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        tracing::debug!(?initialization, "derived catalog admission prepared");
        if journal.warn_over_limit()?.is_break() {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let checked = checkpoint();
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked?;
        Ok(ControlFlow::Continue((journal, isolation)))
    }

    fn accept_open(
        prepared: ControlFlow<(), (Self, Option<PreparedFamilyIsolation<'_>>)>,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        let ControlFlow::Continue((journal, isolation)) = prepared else {
            return Ok(ControlFlow::Break(()));
        };
        journal.publish_accepted_isolations([isolation, None])?;
        Ok(ControlFlow::Continue(journal))
    }

    /// Warns, at every open, that the catalogue holds more than a configured limit allows: it is kept whole and only
    /// declines the optional writes that would grow it.
    fn warn_over_limit(&self) -> Result<std::ops::ControlFlow<()>, JournalError> {
        match self.catalog_usage() {
            Ok(std::ops::ControlFlow::Continue(usage)) => {
                let exceeded = usage.exceeded(&self.bounds);
                if !exceeded.is_empty() {
                    tracing::warn!(
                        ?exceeded,
                        namespaces = usage.namespaces,
                        actual_bytes = usage.actual_bytes(),
                        output_bytes = usage.output_bytes(),
                        reserved_bytes = usage.reserved_bytes(),
                        lifecycle_bytes = usage.lifecycle_bytes,
                        byte_limit = self
                            .bounds
                            .limit(precision_resource_bounds::ResourceBound::DerivedCacheSize),
                        namespace_limit = self
                            .bounds
                            .limit(precision_resource_bounds::ResourceBound::DerivedCacheCount),
                        "the derived catalogue holds more than its configured limits allow; optional growth is declined"
                    );
                }
            }
            Ok(std::ops::ControlFlow::Break(())) => return Ok(std::ops::ControlFlow::Break(())),
            Err(
                error @ JournalError::Derived(crate::DerivedError::Bound(
                    precision_resource_bounds::ResourceBoundError::LimitReached {
                        bound: precision_resource_bounds::ResourceBound::PassMemory,
                        ..
                    },
                )),
            ) => {
                // The opening census has already verified the catalogue. Usage
                // figures are advisory and have their own memory admission.
                tracing::debug!(%error, "catalogue usage figures exceed the opening diagnostic memory allowance");
            }
            Err(error) => {
                if matches!(&error, JournalError::Derived(derived) if derived.prevents_damage_attribution())
                {
                    return Err(error);
                }
                tracing::debug!(%error, "the derived catalogue could not be measured at open");
            }
        }
        Ok(std::ops::ControlFlow::Continue(()))
    }

    /// The same journal consulting `hook` at its cut points.
    #[cfg(feature = "fault-injection")]
    #[must_use]
    pub fn with_cut_hook(
        mut self,
        hook: std::sync::Arc<dyn precision_cut_points::CutHook>,
    ) -> Self {
        self.cuts = hook;
        self
    }

    /// Root of the project tree the journal materializes into.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The bounds applied to every file the journal reads.
    #[must_use]
    pub const fn bounds(&self) -> &ResourceBounds {
        &self.bounds
    }

    /// Applies one resource policy to subsequent canonical reads and transactions.
    /// Retained bytes and pending entries remain unchanged and undergo admission when consumed.
    #[must_use]
    pub fn with_bounds(mut self, bounds: ResourceBounds) -> Self {
        self.bounds = bounds;
        self
    }

    /// Declared format target of this journal's current state.
    #[must_use]
    pub const fn format_version(&self) -> &FormatVersion {
        &self.format_version
    }

    /// Outcome of the store schema check made when this journal was opened.
    #[must_use]
    pub const fn schema_admission(&self) -> &StoreSchemaAdmission {
        &self.schema_admission
    }

    /// The families this journal sealed because their rows or their root were structurally unreadable, in the order
    /// it sealed them. Empty when every family it read was sound.
    #[must_use]
    pub fn family_isolations(&self) -> Vec<FamilyIsolation> {
        Self::lock(&self.isolations).reports()
    }

    /// Installs the accepted open and recovery reports in commit order and finalizes their original owners.
    ///
    /// # Errors
    /// A candidate is bound to another Journal, leaving both publications untouched.
    pub fn publish_accepted_isolations(
        &self,
        [open, recovery]: [Option<PreparedFamilyIsolation<'_>>; 2],
    ) -> Result<(), JournalError> {
        if open.is_none() && recovery.is_none() {
            return Ok(());
        }
        if [&open, &recovery]
            .into_iter()
            .flatten()
            .any(|candidate| !candidate.belongs_to(self.instance))
        {
            return Err(JournalError::IsolationJournalMismatch);
        }
        let mut history = Self::lock(&self.isolations);
        let open = open.map(|candidate| candidate.publish_into(&mut history));
        let recovery = recovery.map(|candidate| candidate.publish_into(&mut history));
        if let Some(open) = open {
            open.seal();
        }
        if let Some(recovery) = recovery {
            recovery.seal();
        }
        drop(history);
        Ok(())
    }

    /// The namespaces whose own verification did not fit the pass memory when the project was opened, in canonical
    /// order. Each is held out of the view with the operation that could not run, the limit and the figure it needs; none
    /// is fenced and none refuses the open. Empty when every namespace was verified.
    #[must_use]
    pub fn unverified_namespaces(&self) -> Vec<crate::NamespaceUnverified> {
        Self::lock(&self.unverified)
            .as_ref()
            .map_or_else(Vec::new, |outcomes| outcomes.iter().collect())
    }

    /// A receiver of the events of the entries appended from now on.
    #[must_use]
    pub fn subscribe(&self) -> Receiver<ChangeEvent> {
        let (sender, receiver) = mpsc::channel();
        Self::lock(&self.subscribers).push(sender);
        receiver
    }

    /// Sends `event` to every subscriber still listening.
    pub(super) fn publish(&self, event: &ChangeEvent) {
        Self::lock(&self.subscribers).retain(|subscriber| subscriber.send(event.clone()).is_ok());
    }

    /// Takes the lock of a mutex whose holder cannot leave the data it guards half written.
    pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Admits the stored schema version and writes the supported one, in one transaction.
    ///
    /// Admits the stored schema and layout, and writes the supported schema with the layout control in one transaction.
    ///
    /// Row payload, a mismatched table, or family tables without their control are refused with the bytes unchanged.
    /// A store whose derived tables hold no unique payload takes the predecessor purge and re-execution; a store
    /// with no derived table is initialized. A valid control of the supported schema is admitted without a write.
    fn ensure_schema(
        store: &S,
        bounds: &ResourceBounds,
        supported: &StoreSchemaVersion,
        format: &FormatVersion,
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), StoreSchemaAdmission>, JournalError> {
        let mut writer = store.write()?;
        let ControlFlow::Continue(admission) = Self::admit_layout(
            &mut writer,
            supported,
            &StoreSchemaVersion::family_layout(),
            memory,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if admission == StoreSchemaAdmission::Current {
            return Ok(ControlFlow::Continue(admission));
        }
        Self::validate_retained_state(&writer, bounds, format)?;
        if checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if let StoreSchemaAdmission::Restamped { to, .. } = &admission {
            // A re-stamp keeps the materialized family tables and the initialized control; only the version moves.
            writer.put(STATE_TABLE, SCHEMA_KEY, to.to_string().as_bytes())?;
        } else {
            Self::write_first_family_layout(&mut writer, supported)?;
        }
        if checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        writer
            .commit()
            .map_err(|source| JournalError::CommitUncertain {
                sequence: None,
                source,
            })?;
        Ok(ControlFlow::Continue(admission))
    }

    /// Refuses a stored schema this build can neither read nor upgrade.
    ///
    /// The comparison is decided in both directions before any layout read, the family directory and the routes
    /// included: a store a newer build wrote is not this build's to classify, and no layout check may name a lift that
    /// would rewrite it.
    fn require_admissible_schema(
        stored: Option<&StoreSchemaVersion>,
        supported: &StoreSchemaVersion,
    ) -> Result<(), JournalError> {
        match stored {
            Some(found) if found > supported => Err(JournalError::SchemaTooNew {
                found: found.to_string(),
                supported: supported.to_string(),
            }),
            Some(found) if found < supported && !found.is_known_predecessor() => {
                Err(JournalError::SchemaUpgradeUnavailable {
                    found: found.to_string(),
                    supported: supported.to_string(),
                })
            }
            _ => Ok(()),
        }
    }

    /// Descriptor record of every generation that is present or selected, in generation order.
    ///
    /// The selected generation must have one, and so must every other generation that holds a family table.
    fn read_descriptors<'workspace, 'resources, A>(
        writer: &S::Writer,
        generations: impl Iterator<Item = FamilyGeneration>,
        memory: &'workspace ScopedMemory<'resources, A>,
        checked: &impl Fn() -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<(), DescriptorRecords<'workspace, 'resources, A>>, JournalError>
    where
        A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    {
        let mut descriptors = IsolationBuffer::new(memory);
        for generation in generations {
            if let Err(index) = descriptors
                .entries
                .binary_search_by_key(&generation, |(generation, _)| *generation)
            {
                // A one-family catalogue has only one descriptor to keep through route review.
                let admitted = if descriptors.entries.is_empty() {
                    descriptors.reserve_checked(1)?
                } else {
                    descriptors.reserve_next_checked()?
                };
                if admitted.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                descriptors.entries.insert(index, (generation, None));
            }
        }
        for (generation, record) in &mut descriptors.entries {
            if checked()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            *record = read_layout_record(writer, &FamilyDescriptor::key(*generation), |bytes| {
                FamilyDescriptor::decode(bytes, *generation)
            })?;
        }
        Ok(ControlFlow::Continue(descriptors))
    }

    /// The admission of the store the writer reads: its stored schema, layout control, selector, descriptors, routes
    /// and classified content, decided without a write other than the predecessor purge an admitted predecessor takes.
    ///
    /// # Errors
    ///
    /// The typed refusal of the first check that fails, and the store errors.
    pub(super) fn admit_layout(
        writer: &mut S::Writer,
        supported: &StoreSchemaVersion,
        family_layout: &StoreSchemaVersion,
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
    ) -> Result<ControlFlow<(), StoreSchemaAdmission>, JournalError> {
        let checked = || checked_checkpoint(&mut || checkpoint());
        if checked()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let stored = read_layout_record(writer, SCHEMA_KEY, |bytes| {
            let text = std::str::from_utf8(bytes).map_err(JournalError::SchemaEncoding)?;
            StoreSchemaVersion::parse(text).map_err(JournalError::SchemaVersion)
        })?
        .transpose()?;
        Self::require_admissible_schema(stored.as_ref(), supported)?;
        if checked()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let control = read_layout_record(writer, LAYOUT_CONTROL_KEY, LayoutControl::decode)?;
        let selector = read_layout_record(writer, LAYOUT_SELECTOR_KEY, LayoutSelector::decode)?;
        let ControlFlow::Continue(inventory) = LayoutInventory::read(writer, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let tables = inventory.tables();
        let ControlFlow::Continue(content) =
            classify_layout(writer, &inventory, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        // A backend that may change its read view must still refresh the family names after classification.
        let refreshed;
        let families = if writer.has_stable_read_view() {
            tables
        } else {
            let ControlFlow::Continue(second) =
                inventory.refresh_families(writer, memory, checkpoint)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            refreshed = second;
            refreshed.tables()
        };
        // A selector that does not decode names no generation.
        let selected = selector
            .and_then(Result::ok)
            .map(LayoutSelector::generation);
        let generations = families.iter().map(LayoutTable::generation).chain(selected);
        let ControlFlow::Continue(descriptors) =
            Self::read_descriptors(writer, generations, memory, &checked)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        // Routes are reviewed against the active families alone: a sealed family keeps its headers and is named by no
        // route, and a descriptor that does not validate is refused before the routes matter.
        let active = descriptors
            .entries
            .iter()
            .filter_map(|(generation, record)| {
                let descriptor = (*record)?.ok()?;
                (descriptor.state() == FamilyState::Active).then_some(*generation)
            });
        let ControlFlow::Continue(routes) =
            crate::derived::review_routes(writer, active, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        // The open reads the whole family directory whatever generations hold tables: a descriptor row it refuses is a
        // refusal of this decision, so the check, the lift and the open name the same one. It is read with the other
        // layout reads, before the admission writes anything, so no refusal can follow the predecessor purge.
        if checked()?.is_break()
            || crate::derived::FamilyDirectory::validate(writer)?.is_break()
            || checked()?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let layout = StoredLayout {
            control: control.as_ref(),
            selector,
            descriptors: &descriptors.entries,
            tables,
            families,
            reserved: inventory.reserved(),
            routes,
        };
        let admitted = Self::decide_admission(
            writer,
            stored.as_ref(),
            layout,
            content,
            (supported, family_layout),
            &|refusal| Self::report_layout_refusal(stored.as_ref(), layout, refusal, memory),
        );
        if projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map(ControlFlow::Continue)
    }

    /// Writes the supported schema with the layout control, selector and descriptor of the first family generation.
    ///
    /// The control is pending materialization: the catalogue root is written when the derived catalogue is initialized.
    pub(super) fn write_first_family_layout(
        writer: &mut S::Writer,
        supported: &StoreSchemaVersion,
    ) -> Result<(), JournalError> {
        writer.put(STATE_TABLE, SCHEMA_KEY, supported.to_string().as_bytes())?;
        writer.put(
            STATE_TABLE,
            LAYOUT_CONTROL_KEY,
            &LayoutControl::new(
                LayoutControlTag::FamilyLayoutImmutableNamespaceEditions,
                LayoutControlState::PendingMaterialization,
            )
            .encode(),
        )?;
        writer.put(
            STATE_TABLE,
            LAYOUT_SELECTOR_KEY,
            &LayoutSelector::first().encode(),
        )?;
        writer.put(
            STATE_TABLE,
            &FamilyDescriptor::key(FamilyGeneration::FIRST),
            &FamilyDescriptor::active(FamilyGeneration::FIRST).encode(),
        )?;
        Ok(())
    }

    /// The admission of a store from its stored schema, its layout control and its classified content.
    ///
    /// Returns `Current` only for a valid control of the supported schema; every other admission writes.
    fn decide_admission(
        writer: &mut impl StoreWriter,
        stored: Option<&StoreSchemaVersion>,
        layout: StoredLayout<'_>,
        content: LayoutContent<'_>,
        (supported, family_layout): (&StoreSchemaVersion, &StoreSchemaVersion),
        refuse: &impl Fn(LayoutRefusal<'_>) -> JournalError,
    ) -> Result<StoreSchemaAdmission, JournalError> {
        match (stored, layout.control) {
            (None, Some(_)) => Err(refuse(LayoutRefusal::Fixed(
                StoreLayoutRefusal::ControlWithoutSchema,
            ))),
            (None, None) => match content {
                LayoutContent::Absent => Ok(StoreSchemaAdmission::Created),
                other => Err(refuse(LayoutRefusal::Content(
                    other,
                    StoreLayoutRefusal::WithoutSchema,
                ))),
            },
            (Some(found_version), _) => match found_version.cmp(supported) {
                std::cmp::Ordering::Equal => {
                    Self::admit_equal(writer, found_version, layout, content, refuse)
                }
                std::cmp::Ordering::Greater => Err(JournalError::SchemaTooNew {
                    found: found_version.to_string(),
                    supported: supported.to_string(),
                }),
                std::cmp::Ordering::Less => Self::admit_older(
                    writer,
                    found_version,
                    layout,
                    content,
                    (supported, family_layout),
                    refuse,
                ),
            },
        }
    }

    /// Admission of a store at the supported schema: a valid control is admitted, and a store without one takes the
    /// predecessor purge only when it holds no unique payload.
    fn admit_equal(
        writer: &mut impl StoreWriter,
        found: &StoreSchemaVersion,
        layout: StoredLayout<'_>,
        content: LayoutContent<'_>,
        refuse: &impl Fn(LayoutRefusal<'_>) -> JournalError,
    ) -> Result<StoreSchemaAdmission, JournalError> {
        if let Some(control) = layout.control {
            Self::admit_controlled(control, layout, content, refuse)?;
            return Ok(StoreSchemaAdmission::Current);
        }
        match content {
            LayoutContent::Absent | LayoutContent::NoRowPayload => {
                Self::upgrade_schema(writer, found.clone())
            }
            other => Err(refuse(LayoutRefusal::Content(
                other,
                StoreLayoutRefusal::WithoutSchema,
            ))),
        }
    }

    /// Admission of a store that carries its layout control: the control decodes, the content is the family layout's,
    /// the layout selector decodes, the selected generation has a valid descriptor, and every other generation that
    /// holds a family table has one too. Every namespace header has a route that decodes and names the generation of its table.
    ///
    /// # Errors
    ///
    /// The typed refusal of the first check that fails; every refusal leaves the store unchanged.
    fn admit_controlled(
        control: &Result<LayoutControl, LayoutControlError>,
        layout: StoredLayout<'_>,
        content: LayoutContent<'_>,
        refuse: &impl Fn(LayoutRefusal<'_>) -> JournalError,
    ) -> Result<(), JournalError> {
        if let Err(source) = control {
            return Err(JournalError::LayoutControlRefused {
                source: source.clone(),
            });
        }
        match content {
            LayoutContent::Absent | LayoutContent::FamilyTables => {}
            other => {
                return Err(refuse(LayoutRefusal::Content(
                    other,
                    StoreLayoutRefusal::LegacyBesideControl,
                )));
            }
        }
        let selected = Self::selector_of(layout.selector, refuse)?.generation();
        let selected_descriptor =
            Self::descriptor(layout.descriptors, selected).ok_or_else(|| {
                refuse(LayoutRefusal::Fixed(
                    StoreLayoutRefusal::FamilyDescriptorMissing,
                ))
            })?;
        if selected_descriptor
            .map_err(|source| JournalError::FamilyDescriptorRefused { source })?
            .state()
            == FamilyState::Sealed
        {
            return Err(refuse(LayoutRefusal::Fixed(
                StoreLayoutRefusal::SelectedFamilySealed {
                    generation: selected.get(),
                },
            )));
        }
        let mut has_unlisted = false;
        for generation in layout
            .families
            .iter()
            .map(LayoutTable::generation)
            .filter(|generation| *generation != selected)
        {
            match Self::descriptor(layout.descriptors, generation) {
                Some(descriptor) => {
                    descriptor
                        .map_err(|source| JournalError::FamilyDescriptorRefused { source })?;
                }
                None => has_unlisted = true,
            }
        }
        if has_unlisted {
            return Err(refuse(LayoutRefusal::Unlisted));
        }
        if layout.routes.missing > 0 {
            return Err(refuse(LayoutRefusal::Fixed(
                StoreLayoutRefusal::NamespaceWithoutRoute {
                    count: layout.routes.missing,
                },
            )));
        }
        if layout.routes.dangling > 0 {
            return Err(refuse(LayoutRefusal::Fixed(
                StoreLayoutRefusal::RouteWithoutHeader {
                    count: layout.routes.dangling,
                },
            )));
        }
        match layout.routes.refused {
            Some(source) => Err(JournalError::NamespaceRouteRefused { source }),
            None => Ok(()),
        }
    }

    /// Admission of a store at an older schema: the control-bearing predecessor is re-stamped when the family layout
    /// names the supported version; every other store with a control is refused, and an older store without one
    /// takes only the admitted predecessors, without any family or row payload.
    fn admit_older(
        writer: &mut impl StoreWriter,
        found: &StoreSchemaVersion,
        layout: StoredLayout<'_>,
        content: LayoutContent<'_>,
        (supported, family_layout): (&StoreSchemaVersion, &StoreSchemaVersion),
        refuse: &impl Fn(LayoutRefusal<'_>) -> JournalError,
    ) -> Result<StoreSchemaAdmission, JournalError> {
        if let Some(control) = layout.control {
            let Some(to) = restamp_target(found, family_layout, supported) else {
                return Err(refuse(LayoutRefusal::Fixed(
                    StoreLayoutRefusal::ControlOnOlderSchema,
                )));
            };
            Self::admit_controlled(control, layout, content, refuse)?;
            return Ok(StoreSchemaAdmission::Restamped {
                from: found.clone(),
                to,
            });
        }
        match content {
            LayoutContent::NoRowPayload | LayoutContent::Absent => {}
            other => {
                return Err(refuse(LayoutRefusal::Content(
                    other,
                    StoreLayoutRefusal::WithoutSchema,
                )));
            }
        }
        if found.is_upgradable_predecessor() {
            Self::upgrade_schema(writer, found.clone())
        } else {
            Err(JournalError::SchemaUpgradeUnavailable {
                found: found.to_string(),
                supported: supported.to_string(),
            })
        }
    }

    /// The layout selector of a store whose layout control is valid: a missing or undecodable one is refused.
    fn selector_of(
        selector: Option<Result<LayoutSelector, LayoutDirectoryError>>,
        refuse: &impl Fn(LayoutRefusal<'_>) -> JournalError,
    ) -> Result<LayoutSelector, JournalError> {
        match selector {
            None => Err(refuse(LayoutRefusal::Fixed(
                StoreLayoutRefusal::LayoutSelectorMissing,
            ))),
            Some(selector) => {
                selector.map_err(|source| JournalError::LayoutSelectorRefused { source })
            }
        }
    }

    /// The decoded record or typed refusal under `generation`, when the point lookup found one.
    fn descriptor(
        descriptors: &[(FamilyGeneration, DescriptorRecord)],
        generation: FamilyGeneration,
    ) -> DescriptorRecord {
        descriptors
            .binary_search_by_key(&generation, |(found, _)| *found)
            .ok()
            .and_then(|index| descriptors.get(index))
            .and_then(|(_, record)| *record)
    }

    /// Materializes only the chosen refusal and retains copies of variable-length names under the caller's account.
    fn report_layout_refusal(
        found: Option<&StoreSchemaVersion>,
        layout: StoredLayout<'_>,
        refusal: LayoutRefusal<'_>,
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    ) -> JournalError {
        let rendered = || -> Result<_, JournalError> {
            let refuse_names = |names| StoreLayoutRefusal::ReservedTableName { names };
            let detail = match refusal {
                LayoutRefusal::Fixed(refusal) => (refusal, None),
                LayoutRefusal::Content(content, fallback) => match content {
                    LayoutContent::RowPayload { roles } => (
                        StoreLayoutRefusal::RowPayload {
                            roles: roles.into_iter().flatten().collect(),
                        },
                        None,
                    ),
                    LayoutContent::Mismatched { role } => {
                        let (role, custody) =
                            retain_layout_refusal(memory, role.len() as u64, || {
                                role.copy().map_err(JournalError::from)
                            })?;
                        (StoreLayoutRefusal::Mismatched { role }, Some(custody))
                    }
                    LayoutContent::FamilyTables => {
                        let (roles, custody) = retain_layout_names(
                            layout
                                .tables
                                .iter()
                                .filter(|table| table.present.get())
                                .map(LayoutTable::name),
                            memory,
                        )?;
                        (
                            StoreLayoutRefusal::FamilyWithoutControl { roles },
                            Some(custody),
                        )
                    }
                    LayoutContent::Reserved => {
                        let (names, custody) = retain_layout_names(
                            layout.reserved.iter().map(|name| LayoutName::Literal(name)),
                            memory,
                        )?;
                        (refuse_names(names), Some(custody))
                    }
                    LayoutContent::Absent | LayoutContent::NoRowPayload | LayoutContent::Mixed => {
                        (fallback, None)
                    }
                },
                LayoutRefusal::Unlisted => {
                    let (names, custody) = retain_layout_names(
                        layout
                            .families
                            .iter()
                            .filter(|table| {
                                Self::descriptor(layout.descriptors, table.generation()).is_none()
                            })
                            .map(LayoutTable::name),
                        memory,
                    )?;
                    (refuse_names(names), Some(custody))
                }
            };
            Ok(detail)
        };
        match rendered() {
            Ok((refusal, diagnostic_memory)) => JournalError::StoreLayoutRefused {
                found: found.map_or_else(|| "none".to_owned(), ToString::to_string),
                refusal,
                diagnostic_memory,
            },
            Err(error) => error,
        }
    }

    /// Discard derived rows and retain the exact admitted predecessor in this transaction.
    fn upgrade_schema(
        writer: &mut impl StoreWriter,
        from: StoreSchemaVersion,
    ) -> Result<StoreSchemaAdmission, JournalError> {
        Ok(StoreSchemaAdmission::Upgraded {
            from,
            discarded: DerivedDiscard::purge(writer)?,
        })
    }
}

/// Retains only the decoded result, leaving interpretation of a stored refusal to admission order.
fn read_layout_record<T>(
    reader: &impl StoreRead,
    key: &[u8],
    decode: impl FnMut(&[u8]) -> T,
) -> Result<Option<T>, JournalError> {
    crate::tables::inspect_value(reader, STATE_TABLE, key, decode)
}

type DescriptorRecord = Option<Result<FamilyDescriptor, LayoutDirectoryError>>;

enum LayoutRefusal<'names> {
    Fixed(StoreLayoutRefusal),
    Content(LayoutContent<'names>, StoreLayoutRefusal),
    Unlisted,
}

fn retain_layout_names<'names>(
    names: impl Iterator<Item = LayoutName<'names>> + Clone,
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
) -> Result<(Vec<String>, triomphe::Arc<DetachedMemoryReservation>), JournalError> {
    let count = names.clone().count();
    let bytes = names.clone().try_fold(0_u64, |current, name| {
        let additional = (size_of::<String>() as u64).saturating_add(name.len() as u64);
        current
            .checked_add(additional)
            .ok_or(DerivedError::AccountingOverflow {
                current,
                additional,
            })
    })?;
    retain_layout_refusal(memory, bytes, || {
        let mut owned = Vec::new();
        owned
            .try_reserve_exact(count)
            .map_err(|source| DerivedError::CatalogPlanAllocation { source })?;
        for name in names {
            owned.push(name.copy()?);
        }
        Ok(owned)
    })
}

fn retain_layout_refusal<T>(
    memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
    bytes: u64,
    render: impl FnOnce() -> Result<T, JournalError>,
) -> Result<(T, triomphe::Arc<DetachedMemoryReservation>), JournalError> {
    let guard_bytes = crate::derived::shared_allocation_size::<DetachedMemoryReservation>()
        .ok_or(JournalError::IsolationDiagnosticLayout)?;
    let bytes = bytes
        .checked_add(guard_bytes)
        .ok_or(DerivedError::AccountingOverflow {
            current: bytes,
            additional: guard_bytes,
        })?;
    let admitted = memory.reserve(bytes);
    if projection_entry()?.is_break() {
        return Err(DerivedError::UnreportedSourceInspection.into());
    }
    let mut admitted = admitted.map_err(Into::<DerivedError>::into)?;
    let owned = render()?;
    let custody = admitted.detach();
    if projection_entry()?.is_break() {
        return Err(DerivedError::UnreportedSourceInspection.into());
    }
    let custody = custody
        .map_err(|source| JournalError::LayoutRefusalDetach(source.map_admission(Into::into)))?;
    let custody = UniqueArc::try_new(custody)
        .map_err(JournalError::LayoutRefusalAllocation)?
        .shareable();
    Ok((owned, custody))
}

/// The layout state of a store read before its admission: its control, its layout selector, the family descriptor
/// read under each generation present or selected (`None` when the key is absent), and its family tables.
#[derive(Clone, Copy)]
struct StoredLayout<'stored> {
    control: Option<&'stored Result<LayoutControl, LayoutControlError>>,
    selector: Option<Result<LayoutSelector, LayoutDirectoryError>>,
    descriptors: &'stored [(FamilyGeneration, DescriptorRecord)],
    tables: &'stored [LayoutTable],
    families: &'stored [LayoutTable],
    reserved: &'stored [String],
    routes: RouteReview,
}

impl<S: Store> fmt::Debug for Journal<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Journal")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}
