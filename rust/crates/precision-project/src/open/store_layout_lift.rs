use std::path::Path;

use precision_attribution::AttributionRecord;
use precision_journal::{Journal, StoreLayoutLift};
use precision_store::{OpenError, Store};
use precision_version_control::VersionControl;

use super::OpenOptions;
use crate::constants::{LOCAL_STATE_DIRECTORY, STORE_FILE_NAME};
use crate::coordinator::refuse_tracked_state;
use crate::error::ProjectError;

/// Lifts the refusal of the store of the project at `root`, on the operator's explicit decision.
///
/// A store whose derived representation this build refuses cannot be opened, so the lift runs on the store before
/// any journal or project is built over it. It discards the derived representation, keeps the canonical tree and
/// the journal, and marks every lost baseline unavailable; the next open replays what is pending and regenerates the
/// derived catalogue. The bounds and the tracking level are those of `options`.
///
/// # Errors
///
/// [`ProjectError::NotAProject`] when the directory holds no store, [`ProjectError::StoreHeld`] when another process
/// holds it, and the lift refusals of the journal: an LLM-origin request, a store that is admitted as it is, a
/// refusal the lift cannot remedy.
pub fn lift_store_layout<S: Store, V: VersionControl>(
    root: &Path,
    version_control: &V,
    options: &OpenOptions,
    who: &AttributionRecord,
) -> Result<StoreLayoutLift, ProjectError> {
    // Before the store is reached by its path.
    refuse_tracked_state(root, version_control)?;
    let path = root.join(LOCAL_STATE_DIRECTORY).join(STORE_FILE_NAME);
    if !path.is_file() {
        return Err(ProjectError::NotAProject {
            path: root.to_path_buf(),
        });
    }
    let store = S::open(&path).map_err(|error| match error {
        OpenError::AlreadyOpen => ProjectError::StoreHeld { path: path.clone() },
        other @ OpenError::Backend(_) => ProjectError::Open(other),
    })?;
    lift_store_layout_on(&store, options, who)
}

/// Lifts the refusal of a store the caller already holds, on the operator's explicit decision.
///
/// A process that serves a refused store holds it for as long as it serves, so it lifts the store it holds: the lift
/// and the open that follows it (see [`Project::open_on`](crate::Project::open_on)) use the one open store, and no
/// other process can take the store between them. [`lift_store_layout`] is this lift over a store opened by path.
///
/// # Errors
///
/// The lift refusals of the journal: an LLM-origin request, a store that is admitted as it is, a refusal the lift
/// cannot remedy. A refusal leaves the store unchanged.
pub fn lift_store_layout_on<S: Store>(
    store: &S,
    options: &OpenOptions,
    who: &AttributionRecord,
) -> Result<StoreLayoutLift, ProjectError> {
    Ok(Journal::lift_store_layout(
        store,
        options.bounds(),
        who,
        options.tracking_level(),
    )?)
}

/// Decides whether this build admits the derived layout of a store the caller holds, without changing it.
///
/// # Errors
///
/// [`ProjectError::Journal`] with the typed refusal the open would give, see
/// [`JournalError::store_layout_refusal_kind`](precision_journal::JournalError::store_layout_refusal_kind), and the
/// store errors.
pub fn check_store_layout<S: Store>(store: &S) -> Result<(), ProjectError> {
    Journal::check_store_layout(store)?;
    Ok(())
}
