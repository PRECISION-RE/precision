use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
#[cfg(feature = "fault-injection")]
use std::sync::Arc;

use precision_version_control::VersionControlError;

use super::repository_setup::RepositorySetup;
use crate::constants::{ATTRIBUTES_FILE, IGNORE_FILE, PROJECT_DIRECTORY, REPOSITORY_ENTRY};

/// Version control of a project tree over the git repository at its root.
pub struct GixVersionControl {
    pub(crate) repository: gix::ThreadSafeRepository,
    pub(crate) root: PathBuf,
    #[cfg(feature = "fault-injection")]
    pub(crate) cuts: Arc<dyn precision_cut_points::CutHook>,
}

impl GixVersionControl {
    /// Opens the repository whose working tree is `root`.
    ///
    /// # Errors
    ///
    /// [`VersionControlError::NotARepository`] when `root` holds no repository.
    /// [`VersionControlError::Linked`] when a file the version control reads or writes is a link.
    pub fn open(root: &Path) -> Result<Self, VersionControlError> {
        let repository = Self::open_repository(root)?;
        Self::look_at_managed(root)?;
        Ok(Self::from_repository(repository, root))
    }

    /// Refuses a link at a file the version control reads and writes at the root of the working tree.
    fn look_at_managed(root: &Path) -> Result<(), VersionControlError> {
        for managed in [ATTRIBUTES_FILE, IGNORE_FILE] {
            precision_no_follow::look(root, managed)?;
        }
        Ok(())
    }

    /// Opens the repository whose working tree is `root`.
    /// Missing repository entries remain distinct from inspection and repository failures.
    ///
    /// # Errors
    ///
    /// [`VersionControlError::NotARepository`] when the repository entry is absent.
    /// [`VersionControlError::Io`] when the repository entry cannot be inspected.
    /// [`VersionControlError::Git`] when the repository cannot be opened.
    pub(crate) fn open_repository(root: &Path) -> Result<gix::Repository, VersionControlError> {
        let entry = root.join(REPOSITORY_ENTRY);
        match fs::symlink_metadata(&entry) {
            Ok(_) => {}
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Err(VersionControlError::NotARepository {
                    path: root.to_path_buf(),
                });
            }
            Err(source) => {
                return Err(VersionControlError::Io {
                    path: entry,
                    source,
                });
            }
        }
        gix::open(root).map_err(|error| VersionControlError::git("open the repository", error))
    }

    /// Opens the repository at `root`, creating it when there is none, and installs `setup` in it.
    ///
    /// Installing is idempotent: it adds the ignore and attribute lines and the merge driver only where they are
    /// missing, and leaves everything else of the user's files alone.
    ///
    /// # Errors
    ///
    /// [`VersionControlError`] when the repository cannot be created or the setup cannot be written.
    /// [`VersionControlError::Linked`] when a file of a project is a link, before anything is created.
    pub fn initialize(root: &Path, setup: &RepositorySetup) -> Result<Self, VersionControlError> {
        // A folder that came from somebody else can already hold what a project would write.
        let received = || -> Result<(), VersionControlError> {
            precision_no_follow::look_below(root, PROJECT_DIRECTORY)?;
            Self::look_at_managed(root)
        };
        let repository = match Self::open_repository(root) {
            Ok(repository) => {
                received()?;
                repository
            }
            Err(VersionControlError::NotARepository { .. }) => {
                received()?;
                gix::init(root)
                    .map_err(|error| VersionControlError::git("create the repository", error))?
            }
            Err(error) => return Err(error),
        };
        let connector = Self::from_repository(repository, root);
        connector.install(setup)?;
        Ok(connector)
    }

    /// The same connector consulting `hook` at its cut points.
    #[cfg(feature = "fault-injection")]
    #[must_use]
    pub fn with_cut_hook(mut self, hook: Arc<dyn precision_cut_points::CutHook>) -> Self {
        self.cuts = hook;
        self
    }

    fn from_repository(repository: gix::Repository, root: &Path) -> Self {
        Self {
            repository: repository.into_sync(),
            root: root.to_path_buf(),
            #[cfg(feature = "fault-injection")]
            cuts: Arc::new(precision_cut_points::NoCuts),
        }
    }

    /// A repository handle for the current thread.
    pub(crate) fn repo(&self) -> gix::Repository {
        self.repository.to_thread_local()
    }
}

impl fmt::Debug for GixVersionControl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GixVersionControl")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}
