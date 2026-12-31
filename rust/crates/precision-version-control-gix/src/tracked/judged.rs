//! What one repository can be asked about, and what it costs when it cannot answer.
//!
//! The repository of the project answers or the project is refused, as for every other question about it.
//! A repository above it is another matter: what this machine alone can have damaged is told and passed by, and what
//! an author can have written refuses the project.
//! One that another account owns is judged the same way, without any of its configuration.
//! When it cannot be read and `safe.directory` does not name it, the project is refused with that step.

use std::error::Error;
use std::path::{Path, PathBuf};

use gix::ObjectId;
use gix::bstr::BStr;
use precision_version_control::VersionControlError;

use super::found::{Found, Place};
use super::levels::{Entry, Reached, Way};
use crate::constants::REPOSITORY_ENTRY;
use crate::repository::{
    GixVersionControl, Owner, open_trusted, owned_by_this_account, refuse_unallowed_redirection,
};

/// A repository that holds the folder that is asked about.
pub(super) struct Judged {
    working_tree: PathBuf,
    /// `None` for a repository above the project that could not be opened.
    repository: Option<gix::Repository>,
    kind: Kind,
}

/// Whose repository is asked, which says what it costs when it cannot answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// That of the project.
    Own,
    /// One above the project that this account can be served from.
    Above,
    /// One above the project that another account owns and that nothing allows.
    Refused,
}

/// Why a part of a repository gave no answer.
enum Unanswered {
    /// This machine cannot read it.
    Unreadable(VersionControlError),
    /// What it holds is not what git records, which an author can have written.
    Malformed(VersionControlError),
}

impl Judged {
    pub(super) fn own(repository: gix::Repository, working_tree: &Path) -> Self {
        Self {
            working_tree: working_tree.to_path_buf(),
            repository: Some(repository),
            kind: Kind::Own,
        }
    }

    /// Adds what the index and the commit of the branch hold along `way`.
    /// `unreadable` is told of each part of a repository above the project that could not be read.
    pub(super) fn add(
        &self,
        way: &Way<'_>,
        found: &mut Found,
        unreadable: &mut dyn FnMut(&(dyn Error + 'static)),
    ) -> Result<(), VersionControlError> {
        let Some(repository) = &self.repository else {
            return Ok(());
        };
        let parts = [
            (Place::Index, Self::in_index(repository, way)),
            (Place::Tip, Self::in_tip(repository, way)),
        ];
        for (place, answer) in parts {
            match (answer, self.kind) {
                (Ok(paths), _) => {
                    for path in paths {
                        found.insert(&self.working_tree, path, place);
                    }
                }
                (Err(Unanswered::Unreadable(cause)), Kind::Above) => unreadable(&cause),
                (Err(Unanswered::Malformed(cause)), Kind::Above) => {
                    return Err(VersionControlError::EnclosingRepository {
                        path: self.working_tree.clone(),
                        source: Box::new(cause),
                    });
                }
                (Err(_), Kind::Refused) => {
                    return Err(VersionControlError::RepositoryNotOwned {
                        path: self.working_tree.clone(),
                    });
                }
                (Err(Unanswered::Unreadable(cause) | Unanswered::Malformed(cause)), Kind::Own) => {
                    return Err(cause);
                }
            }
        }
        Ok(())
    }

    fn in_index(repository: &gix::Repository, way: &Way<'_>) -> Result<Vec<Reached>, Unanswered> {
        let index = repository
            .try_index()
            .map_err(unreadable("read the index"))?;
        Ok(index.map_or_else(Vec::new, |index| {
            let paths: Vec<&BStr> = index
                .entries()
                .iter()
                .map(|entry| entry.path(&index))
                .collect();
            way.in_index(paths)
        }))
    }

    fn in_tip(repository: &gix::Repository, way: &Way<'_>) -> Result<Vec<Reached>, Unanswered> {
        let head = repository.head().map_err(unreadable("read HEAD"))?;
        if head.is_unborn() {
            return Ok(Vec::new());
        }
        let commit = head
            .into_peeled_id()
            .map_err(unreadable("resolve HEAD"))?
            .object()
            .map_err(unreadable("read the commit of HEAD"))?
            .try_into_commit()
            .map_err(malformed("read HEAD as a commit"))?;
        let tree: ObjectId = commit
            .tree_id()
            .map_err(malformed("decode the commit of HEAD"))?
            .detach();
        way.in_tree(tree, |tree| Self::entries(repository, tree))
    }

    fn entries(repository: &gix::Repository, tree: ObjectId) -> Result<Vec<Entry>, Unanswered> {
        let tree = repository
            .find_tree(tree)
            .map_err(unreadable("read a tree"))?;
        let decoded = tree.decode().map_err(malformed("decode a tree"))?;
        Ok(decoded
            .entries
            .iter()
            .map(|entry| Entry {
                name: entry.filename.to_owned(),
                folder: entry.mode.is_tree(),
                id: entry.oid.to_owned(),
            })
            .collect())
    }
}

fn unreadable<E: Into<Box<dyn Error + Send + Sync>>>(
    operation: &'static str,
) -> impl FnOnce(E) -> Unanswered {
    move |error| Unanswered::Unreadable(VersionControlError::git(operation, error))
}

fn malformed<E: Into<Box<dyn Error + Send + Sync>>>(
    operation: &'static str,
) -> impl FnOnce(E) -> Unanswered {
    move |error| Unanswered::Malformed(VersionControlError::git(operation, error))
}

impl GixVersionControl {
    /// The repository at `working_tree`, above the project, opened without any configuration but its own, which
    /// serves to read it and runs nothing.
    ///
    /// # Errors
    ///
    /// [`VersionControlError::RepositoryNotOwned`] when another account owns it, nothing allows it, and it names
    /// another place or cannot be opened.
    pub(super) fn above(&self, working_tree: &Path) -> Result<Judged, VersionControlError> {
        // Before anything opens it: an opening goes where the repository says.
        refuse_unallowed_redirection(working_tree, self.owner)?;
        let foreign = match self.owner {
            #[cfg(feature = "fault-injection")]
            Owner::Another => true,
            Owner::AsFound => !owned_by_this_account(working_tree),
        };
        let refused = foreign
            && matches!(
                open_trusted(working_tree, self.owner),
                Err(VersionControlError::RepositoryNotOwned { .. })
            );
        let opened = gix::open_opts(
            working_tree.join(REPOSITORY_ENTRY),
            gix::open::Options::isolated(),
        );
        let repository = match opened {
            Ok(repository) => Some(repository),
            Err(_) if refused => {
                return Err(VersionControlError::RepositoryNotOwned {
                    path: working_tree.to_path_buf(),
                });
            }
            Err(cause) => {
                self.tell_once(working_tree, &cause);
                None
            }
        };
        Ok(Judged {
            working_tree: working_tree.to_path_buf(),
            repository,
            kind: if refused { Kind::Refused } else { Kind::Above },
        })
    }
}
