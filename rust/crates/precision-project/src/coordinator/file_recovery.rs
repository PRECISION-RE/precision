use std::fmt;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use precision_attribution::AttributionRecord;
use precision_binary_model::InputIdentity;
use precision_journal::{DivergenceChoice, Journal, PendingDivergence};
use precision_store::{OpenError, Store};
use precision_version_control::VersionControl;

use super::Project;
use super::received::{refuse_linked_tree, refuse_tracked_state};
use crate::constants::{LOCAL_STATE_DIRECTORY, STORE_FILE_NAME};
use crate::{OpenAuthority, OpenOptions, ProjectError};

/// Exclusive access to the first pending change of an existing project.
///
/// Ordinary opening would replay the change before showing it. This opening leaves the working
/// files alone and admits neither an operation nor a checkpoint. Close it before reopening the
/// project, which imports any changes the user kept in the tree.
pub struct FileRecovery<S: Store, V: VersionControl> {
    journal: Journal<S>,
    version_control: V,
    authority: OpenAuthority,
}

impl<S: Store, V: VersionControl> fmt::Debug for FileRecovery<S, V> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileRecovery")
            .field("root", &self.journal.root())
            .finish_non_exhaustive()
    }
}

impl<S: Store, V: VersionControl> FileRecovery<S, V> {
    /// Opens the existing store under the same resource and layout checks as a normal session.
    ///
    /// # Errors
    ///
    /// A missing or busy store, a refused layout or a failure of journal admission.
    pub fn open(
        root: &Path,
        version_control: V,
        options: &OpenOptions,
        authority: OpenAuthority,
    ) -> Result<ControlFlow<(), Self>, ProjectError> {
        if authority.check()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // Before the store is reached by its path.
        refuse_tracked_state(root, &version_control)?;
        let path = root.join(LOCAL_STATE_DIRECTORY).join(STORE_FILE_NAME);
        if !path.try_exists().map_err(|source| ProjectError::Io {
            path: path.clone(),
            source,
        })? {
            return Err(ProjectError::NotAProject {
                path: root.to_owned(),
            });
        }
        refuse_linked_tree(root)?;
        let store = match S::open(&path) {
            Err(OpenError::AlreadyOpen) => return Err(ProjectError::StoreHeld { path }),
            result => result?,
        };
        let journal = {
            let memory = authority.memory();
            if Journal::check_store_layout_in(&store, &memory, &|| authority.checkpoint())?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let ControlFlow::Continue((journal, isolation)) =
                Journal::prepare_open_with_checkpoint(
                    store,
                    root,
                    *options.bounds(),
                    options.clock(),
                    &memory,
                    &authority.opening_checkpoint(),
                )?
            else {
                return Ok(ControlFlow::Break(()));
            };
            // Only a fully admitted project may publish changes to derived families.
            drop(isolation);
            journal
        };
        if authority.check()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(Self {
            journal,
            version_control,
            authority,
        }))
    }

    /// Shows both versions without moving files or replaying a command.
    ///
    /// # Errors
    ///
    /// The errors of reading the branch tip, the journal or the working files.
    pub fn inspect(&self) -> Result<Option<PendingDivergence>, ProjectError> {
        self.authority.checkpoint()?;
        let base = Project::<S, V>::tip_name(&self.version_control)?;
        Ok(self.journal.pending_divergence(base.as_ref())?)
    }

    /// Applies a person's choice to the reviewed versions and returns the names of retained copies.
    ///
    /// # Errors
    ///
    /// An automated or stale choice, a missing divergence or a failure to preserve or write a file.
    pub fn resolve(
        &self,
        reviewed: InputIdentity,
        choice: DivergenceChoice,
        who: &AttributionRecord,
    ) -> Result<Vec<PathBuf>, ProjectError> {
        self.authority.checkpoint()?;
        let base = Project::<S, V>::tip_name(&self.version_control)?;
        Ok(self
            .journal
            .resolve_divergence(reviewed, choice, base.as_ref(), who)?)
    }
}
