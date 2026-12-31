#[cfg(windows)]
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use super::AccountId;
use super::ProjectKey;
use crate::constants::{ENDPOINTS_DIRECTORY, PRIVATE_PARENT_DIRECTORY};
use crate::error::TransportError;
use crate::platform;

/// The folder where the daemon of one project publishes its record, and where its clients read it.
///
/// Every project has a folder of its own, named by its key, below the private location of the user or a chosen folder.
/// Below a chosen folder on Windows the name holds the account too, since such a folder admits one account alone.
/// The private location is the user's runtime directory on Unix and local application data on Windows.
/// Windows admits the user alone in the folder of the project and in the record, and a client checks both.
/// A chosen folder is not judged on Windows: it may admit other accounts.
/// On Unix the chosen folder and the folder of the project in it are the user's alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointDirectory {
    path: PathBuf,
    root: Root,
    project: ProjectKey,
}

/// What the folder of a project is below; the sockets of Unix are in it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Root {
    /// The tree Precision keeps in the private location of the user.
    Private(PathBuf),
    /// The folder the caller chose.
    Chosen(PathBuf),
}

impl EndpointDirectory {
    /// The folder of the project at `project` in the private location of the user.
    ///
    /// # Errors
    ///
    /// [`TransportError::NoPrivateLocation`] when the system names no private directory.
    /// [`TransportError::ProjectPath`] when the project cannot be made canonical.
    pub fn of_project(project: &Path) -> Result<Self, TransportError> {
        let base = platform::private_base().ok_or(TransportError::NoPrivateLocation)?;
        let project = ProjectKey::of(project)?;
        let root = base.join(PRIVATE_PARENT_DIRECTORY);
        Ok(Self {
            path: root.join(ENDPOINTS_DIRECTORY).join(project.as_str()),
            root: Root::Private(root),
            project,
        })
    }

    /// The folder of the project at `project` in `folder`, chosen by the caller.
    ///
    /// # Errors
    ///
    /// [`TransportError::ProjectPath`] when the project cannot be made canonical.
    pub fn chosen(folder: impl Into<PathBuf>, project: &Path) -> Result<Self, TransportError> {
        let folder = folder.into();
        let project = ProjectKey::of(project)?;
        let name = project.as_str().to_owned();
        #[cfg(windows)]
        let name = name_for_account(&name, &AccountId::current()?);
        Ok(Self {
            path: folder.join(name),
            root: Root::Chosen(folder),
            project,
        })
    }

    /// The folder of the project, where the record is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The project whose daemon publishes here.
    #[must_use]
    pub const fn project(&self) -> &ProjectKey {
        &self.project
    }

    /// Socket directory, without the complete project key of the record path.
    pub(crate) fn socket_directory(&self) -> &Path {
        match &self.root {
            Root::Private(root) | Root::Chosen(root) => root,
        }
    }

    /// The root of the private tree; a chosen folder is none, since Windows does not judge it.
    #[cfg(windows)]
    fn private_root(&self) -> Option<&Path> {
        match &self.root {
            Root::Private(root) => Some(root),
            Root::Chosen(_) => None,
        }
    }

    /// Creates the missing folders and verifies the existing private ones.
    /// A private folder that admits another account is refused and left unchanged.
    ///
    /// # Errors
    ///
    /// [`TransportError`] naming a creation, inspection or security failure.
    pub fn prepare(&self) -> Result<(), TransportError> {
        #[cfg(windows)]
        {
            self.prepare_guarded().map(drop)
        }
        #[cfg(unix)]
        {
            platform::prepare_directory(&self.path, self.socket_directory())
        }
    }

    /// Whether the endpoint uses the profile's private tree.
    #[cfg(windows)]
    pub(crate) fn uses_private_root(&self) -> bool {
        self.private_root().is_some()
    }

    /// Retains the private directory objects while the daemon publishes and serves.
    #[cfg(windows)]
    pub(crate) fn prepare_guarded(&self) -> Result<Vec<fs::File>, TransportError> {
        platform::prepare_directory(&self.path, self.private_root())
    }

    /// Reads the record of the project after verifying the folders above it and, on Windows, the record itself.
    ///
    /// A record that names another project is refused: it gives the address of another daemon.
    pub(crate) fn read_record(&self) -> Result<super::EndpointRecord, TransportError> {
        let record = self.read_verified_record()?;
        if record.project() == &self.project {
            Ok(record)
        } else {
            Err(TransportError::RecordOfAnotherProject {
                path: super::EndpointRecord::path_in(&self.path),
            })
        }
    }

    fn read_verified_record(&self) -> Result<super::EndpointRecord, TransportError> {
        let no_daemon = || TransportError::NoDaemon {
            path: super::EndpointRecord::path_in(&self.path),
        };
        #[cfg(unix)]
        {
            platform::verify_directory(&self.path, self.socket_directory()).map_err(|error| {
                match error {
                    TransportError::Directory { source, .. }
                        if source.kind() == std::io::ErrorKind::NotFound =>
                    {
                        no_daemon()
                    }
                    error => error,
                }
            })?;
            super::EndpointRecord::read(&self.path)
        }
        #[cfg(windows)]
        {
            let _guards =
                platform::guard_directory(&self.path, self.private_root()).map_err(|error| {
                    match error {
                        TransportError::SecurityOpen { source, .. }
                            if source.kind() == std::io::ErrorKind::NotFound =>
                        {
                            no_daemon()
                        }
                        error => error,
                    }
                })?;
            super::EndpointRecord::read_private(&self.path)
        }
    }
}

/// The name the folder of the project `key` has for `account` below a chosen folder.
///
/// The folder admits its account alone: with a name of its own, another account that uses the same chosen folder
/// publishes beside it, and serves the project in its turn.
#[cfg(windows)]
fn name_for_account(key: &str, account: &AccountId) -> String {
    format!("{key}.{}", account.as_str())
}

#[cfg(test)]
mod tests {
    use super::{EndpointDirectory, TransportError};

    #[test]
    fn a_project_directory_retains_the_complete_digest() {
        let project = tempfile::tempdir().unwrap();
        let directory = EndpointDirectory::of_project(project.path()).unwrap();
        let key = directory.path().file_name().unwrap().to_str().unwrap();

        assert_eq!(key.len(), 64);
        assert!(key.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn default_socket_addresses_use_the_private_root_without_the_project_key() {
        let project = tempfile::tempdir().unwrap();
        let directory = EndpointDirectory::of_project(project.path()).unwrap();
        let expected = crate::platform::private_base()
            .unwrap()
            .join(crate::constants::PRIVATE_PARENT_DIRECTORY);

        assert_eq!(directory.socket_directory(), expected);
        assert_ne!(directory.socket_directory(), directory.path());
    }

    #[test]
    fn explicit_socket_addresses_use_the_caller_directory() {
        let chosen = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let directory = EndpointDirectory::chosen(chosen.path(), project.path()).unwrap();

        assert_eq!(directory.socket_directory(), chosen.path());
    }

    #[test]
    fn a_chosen_folder_holds_one_folder_of_its_own_per_project() {
        let chosen = tempfile::tempdir().unwrap();
        let one = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let in_chosen =
            |project: &std::path::Path| EndpointDirectory::chosen(chosen.path(), project).unwrap();

        let first = in_chosen(one.path());
        let second = in_chosen(other.path());

        assert_eq!(first.path().parent(), Some(chosen.path()));
        assert_eq!(second.path().parent(), Some(chosen.path()));
        assert_ne!(first.path(), second.path());
        assert_eq!(first, in_chosen(&one.path().join(".")));
        let default = EndpointDirectory::of_project(one.path()).unwrap();
        let key = default.path().file_name().unwrap().to_str().unwrap();
        #[cfg(windows)]
        let key = super::name_for_account(key, &crate::AccountId::current().unwrap());
        assert_eq!(first.path().file_name().unwrap().to_str().unwrap(), key);
    }

    #[cfg(windows)]
    #[test]
    fn a_project_written_in_another_case_has_the_same_folder() {
        let chosen = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let shouted = project.path().to_str().unwrap().to_uppercase();

        assert_eq!(
            EndpointDirectory::chosen(chosen.path(), shouted.as_ref()).unwrap(),
            EndpointDirectory::chosen(chosen.path(), project.path()).unwrap()
        );
    }

    #[cfg(windows)]
    #[test]
    fn two_accounts_have_two_folders_for_one_project_below_a_chosen_folder() {
        let key = "a".repeat(64);
        let named =
            |account| super::name_for_account(&key, &crate::AccountId::parse(account).unwrap());

        assert_ne!(named("S-1-5-21-1-2-3-1001"), named("S-1-5-21-1-2-3-1002"));
    }

    #[test]
    fn a_project_has_one_directory_whichever_way_its_path_is_written() {
        let project = tempfile::tempdir().unwrap();
        let with_dot = project.path().join(".");

        let first = EndpointDirectory::of_project(project.path()).unwrap();
        let second = EndpointDirectory::of_project(&with_dot).unwrap();

        assert_eq!(first, second);
    }

    #[test]
    fn two_projects_have_two_directories() {
        let one = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();

        assert_ne!(
            EndpointDirectory::of_project(one.path()).unwrap(),
            EndpointDirectory::of_project(other.path()).unwrap()
        );
    }

    #[test]
    fn the_directory_of_a_project_is_not_in_the_project() {
        let project = tempfile::tempdir().unwrap();

        let directory = EndpointDirectory::of_project(project.path()).unwrap();

        assert!(!directory.path().starts_with(project.path()));
    }

    #[test]
    fn a_project_that_does_not_exist_has_no_directory() {
        let project = tempfile::tempdir().unwrap();

        let absent = project.path().join("absent");

        for refused in [
            EndpointDirectory::of_project(&absent),
            EndpointDirectory::chosen(project.path(), &absent),
        ] {
            assert!(
                matches!(&refused, Err(TransportError::ProjectPath { path, .. }) if *path == absent),
                "{refused:?}"
            );
        }
    }
}
