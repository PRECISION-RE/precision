use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
#[cfg(feature = "fault-injection")]
use std::sync::Arc;
use std::sync::Mutex;

use precision_version_control::VersionControlError;

use super::redirection::refuse_unallowed_redirection;
use super::repository_setup::RepositorySetup;
use super::trusted_open::{self, Owner};
use crate::constants::{ATTRIBUTES_FILE, IGNORE_FILE, PROJECT_DIRECTORY, REPOSITORY_ENTRY};

/// Version control of a project tree over the git repository at its root.
pub struct GixVersionControl {
    pub(crate) repository: gix::ThreadSafeRepository,
    pub(crate) root: PathBuf,
    /// Who the owner of the repository, and of those above it, is taken to be.
    pub(crate) owner: Owner,
    /// The repositories above the project that were already said to be unreadable.
    pub(crate) told: Mutex<BTreeSet<PathBuf>>,
    #[cfg(feature = "fault-injection")]
    pub(crate) cuts: Arc<dyn precision_cut_points::CutHook>,
}

impl GixVersionControl {
    /// Opens the repository whose working tree is `root`.
    ///
    /// # Errors
    ///
    /// [`VersionControlError::NotARepository`] when `root` holds no repository.
    /// [`VersionControlError::RepositoryNotOwned`] when another account owns it and `safe.directory` does not name
    /// it.
    /// [`VersionControlError::Linked`] when a file the version control reads or writes is a link.
    pub fn open(root: &Path) -> Result<Self, VersionControlError> {
        Self::open_owned(root, Owner::AsFound)
    }

    /// [`Self::open`] with the owner of the repository judged to be another account, which a test cannot be.
    /// Everything after that judgement is what a repository of another account meets, `safe.directory` included.
    ///
    /// # Errors
    ///
    /// The errors of [`Self::open`].
    #[cfg(feature = "fault-injection")]
    pub fn open_as_foreign(root: &Path) -> Result<Self, VersionControlError> {
        Self::open_owned(root, Owner::Another)
    }

    /// The connector over a repository that is trusted and whose managed files are no links.
    fn open_owned(root: &Path, owner: Owner) -> Result<Self, VersionControlError> {
        let repository = Self::open_repository(root, owner)?;
        Self::look_at_managed(root)?;
        Ok(Self::from_repository(repository, root, owner))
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
    /// [`VersionControlError::RepositoryNotOwned`] when it is not trusted.
    /// [`VersionControlError::RepositoryEntryBroken`] when the repository entry leads to no repository.
    pub(crate) fn open_repository(
        root: &Path,
        owner: Owner,
    ) -> Result<gix::Repository, VersionControlError> {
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
        // Before anything follows the entry: asking what it leads to already does.
        refuse_unallowed_redirection(root, owner)?;
        if let Err(source) = gix::discover::is_git(&entry) {
            return Err(VersionControlError::RepositoryEntryBroken {
                entry,
                source: Box::new(source),
            });
        }
        trusted_open::open(root, owner)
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
        Self::initialize_owned(root, setup, Owner::AsFound)
    }

    /// [`Self::initialize`] with the owner judged to be another account, as [`Self::open_as_foreign`] judges it.
    ///
    /// # Errors
    ///
    /// The errors of [`Self::initialize`].
    #[cfg(feature = "fault-injection")]
    pub fn initialize_as_foreign(
        root: &Path,
        setup: &RepositorySetup,
    ) -> Result<Self, VersionControlError> {
        Self::initialize_owned(root, setup, Owner::Another)
    }

    fn initialize_owned(
        root: &Path,
        setup: &RepositorySetup,
        owner: Owner,
    ) -> Result<Self, VersionControlError> {
        // A folder that came from somebody else can already hold what a project would write.
        let received = || -> Result<(), VersionControlError> {
            precision_no_follow::look_below(root, PROJECT_DIRECTORY)?;
            Self::look_at_managed(root)
        };
        let repository = match Self::open_repository(root, owner) {
            Ok(repository) => {
                received()?;
                repository
            }
            Err(VersionControlError::NotARepository { .. }) => {
                received()?;
                gix::init(root)
                    .map_err(|error| VersionControlError::git("create the repository", error))?;
                // A directory of another account is refused as its repository would be.
                Self::open_repository(root, owner)?
            }
            Err(error) => return Err(error),
        };
        let connector = Self::from_repository(repository, root, owner);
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

    fn from_repository(repository: gix::Repository, root: &Path, owner: Owner) -> Self {
        Self {
            repository: repository.into_sync(),
            root: root.to_path_buf(),
            owner,
            told: Mutex::default(),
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
