use std::collections::BTreeMap;
use std::fmt;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use precision_attribution::{AttributionRecord, TrackedAttribution, TrackingLevel};
use precision_binary_model::InputIdentity;
use precision_decoder::Decoder;
use precision_pass_host::{InFlightRecord, PassHost, PassIdentity, PassSelection};
use precision_project::Project;
use precision_project::constants::LOCAL_STATE_DIRECTORY;
use precision_resource_bounds::ResourceBounds;
use precision_store::Store;
use precision_version_control::VersionControl;

use crate::config::{AnalysisParts, OperationsConfig};
use crate::constants::{IN_FLIGHT_FILE_NAME, INPUT_LOCATIONS_FILE_NAME};
use crate::error::OperationError;
use crate::file_in_flight_record::FileInFlightRecord;
use crate::input_locations::InputLocations;
use crate::loaded_input::LoadedInput;
use crate::query::{QueryReport, ReportCache, ReportKey, ReportSlots};

/// Every operation of the registry, over one open project.
///
/// The operations are synchronous and free of any wire type: the surfaces map their requests to these calls and the
/// results back. A pass the operations run goes through the pass host, so a pass that panics or overruns its budget
/// fails alone with a typed error and the project stays usable.
pub struct Operations<S: Store, V: VersionControl> {
    pub(super) project: Project<S, V>,
    pub(super) parts: AnalysisParts,
    pub(super) host: PassHost,
    pub(super) locations: InputLocations,
    /// Where the entry of the local state led when the operations were made, when it is a link.
    pub(super) state_link: Option<PathBuf>,
    pub(super) images: Mutex<BTreeMap<InputIdentity, Arc<LoadedInput>>>,
    /// Stored reports decoded for the queries, reused while their stored bytes keep their identity.
    reports: Mutex<ReportCache<ReportKey, Arc<QueryReport>>>,
    /// Makes the queries that need the same stored report wait for one decode of it.
    report_slots: ReportSlots<ReportKey, QueryReport>,
    pub(super) tracking_level: TrackingLevel,
    pub(super) bounds: ResourceBounds,
    pub(super) disabled_at_start: Vec<PassIdentity>,
    pub(super) selected_coordination: Mutex<()>,
    pub(super) invocations: Mutex<super::derived::InvocationSession>,
}

#[bon::bon]
impl<S: Store, V: VersionControl> Operations<S, V> {
    /// The operations over `project`, run through `parts`.
    ///
    /// The passes a process that died left running are read from the in-flight record and disabled for this run.
    /// Selected native outputs await actual reconstruction before supplying current support.
    /// A nested source stop returns `ControlFlow::Break` without operations.
    ///
    /// # Errors
    ///
    /// [`OperationError::State`] when the in-flight record cannot be read.
    /// [`OperationError::Journal`] for refused selected-output reconstruction admission.
    /// [`OperationError::InvocationSession`] when session entropy is unavailable.
    #[builder]
    pub fn new(
        project: Project<S, V>,
        parts: AnalysisParts,
        config: OperationsConfig,
        context: &precision_pass_host::PassContext,
    ) -> Result<ControlFlow<(), Self>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let checked = context.checkpoint();
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        checked
            .map_err(precision_journal::DerivedError::from)
            .map_err(precision_journal::JournalError::from)?;
        let invocations = super::derived::InvocationSession::new()?;
        let project = project.with_bounds(*config.bounds());
        let state = project.root().join(LOCAL_STATE_DIRECTORY);
        let record = FileInFlightRecord::new(state.join(IN_FLIGHT_FILE_NAME));
        let disabled_at_start = record
            .take_survivors()
            .map_err(|error| OperationError::State {
                path: state.join(IN_FLIGHT_FILE_NAME),
                source: std::io::Error::other(error),
            })?;
        let selection = if config.safe_mode() {
            PassSelection::safe_mode()
        } else {
            PassSelection::normal()
        }
        .disabling_all(disabled_at_start.iter().cloned());
        let record: Arc<dyn InFlightRecord> = Arc::new(record);
        let operations = Self {
            host: PassHost::builder()
                .bounds(*config.bounds())
                .selection(selection)
                .record(record)
                .clock(project.clock())
                .build(),
            locations: InputLocations::new(state.join(INPUT_LOCATIONS_FILE_NAME)),
            state_link: std::fs::read_link(&state).ok(),
            images: Mutex::new(BTreeMap::new()),
            reports: Mutex::default(),
            report_slots: ReportSlots::default(),
            tracking_level: config.tracking_level(),
            bounds: *config.bounds(),
            project,
            parts,
            disabled_at_start,
            selected_coordination: Mutex::new(()),
            invocations: Mutex::new(invocations),
        };
        tracing::debug!("selected analysis validation started");
        let ControlFlow::Continue((validated, validated_at)) =
            operations.validated_selected_namespaces(context)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if operations
            .project()
            .journal()
            .require_selected_reconstruction(&validated, validated_at, context)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        tracing::debug!(
            validated_namespaces = validated.len(),
            "selected analysis validation completed"
        );
        Ok(ControlFlow::Continue(operations))
    }

    /// The project the operations work on.
    #[must_use]
    pub const fn project(&self) -> &Project<S, V> {
        &self.project
    }

    /// Configured resource budgets shared by operations and their boundaries.
    #[must_use]
    pub const fn bounds(&self) -> &ResourceBounds {
        &self.bounds
    }

    /// The pass host every pass runs through.
    #[must_use]
    pub const fn host(&self) -> &PassHost {
        &self.host
    }

    /// The primary decoder, which stored reports are made with, for a consumer that keeps it.
    pub(crate) fn primary_decoder_handle(&self) -> Arc<dyn Decoder> {
        self.parts.primary_decoder_handle()
    }

    /// The passes a process that died left running, disabled for this run.
    #[must_use]
    pub fn disabled_at_start(&self) -> &[PassIdentity] {
        &self.disabled_at_start
    }

    /// Whether the passes run in safe mode.
    #[must_use]
    pub const fn is_safe_mode(&self) -> bool {
        self.host.selection().is_safe_mode()
    }

    /// The tracking level of the attribution of the changes.
    #[must_use]
    pub const fn tracking_level(&self) -> TrackingLevel {
        self.tracking_level
    }

    /// The attribution record projected to the tracking level of the project.
    pub(super) fn tracked(&self, record: &AttributionRecord) -> TrackedAttribution {
        self.tracking_level.project(record)
    }

    pub(super) fn images(&self) -> MutexGuard<'_, BTreeMap<InputIdentity, Arc<LoadedInput>>> {
        Self::lock(&self.images)
    }

    pub(crate) fn reports(&self) -> MutexGuard<'_, ReportCache<ReportKey, Arc<QueryReport>>> {
        Self::lock(&self.reports)
    }

    pub(crate) const fn report_slots(&self) -> &ReportSlots<ReportKey, QueryReport> {
        &self.report_slots
    }

    pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<S: Store, V: VersionControl> fmt::Debug for Operations<S, V> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Operations")
            .field("project", &self.project)
            .field("tracking_level", &self.tracking_level)
            .finish_non_exhaustive()
    }
}
