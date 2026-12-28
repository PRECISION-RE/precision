use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use precision_binary_model::InputIdentity;
use precision_project_format::replace_file;

use crate::error::OperationError;

/// Where each input was loaded from, kept in the local state of the project.
///
/// The project identifies an input by the SHA-256 of its content and does not keep the file, so a later run finds
/// the input again through the path remembered here and checks the content against the identity.
#[derive(Debug)]
pub(crate) struct InputLocations {
    path: PathBuf,
    turn: Mutex<()>,
}

impl InputLocations {
    /// The locations kept in the file at `path`.
    pub(crate) const fn new(path: PathBuf) -> Self {
        Self {
            path,
            turn: Mutex::new(()),
        }
    }

    /// Remembers that `input` was loaded from `location`.
    pub(crate) fn record(
        &self,
        input: InputIdentity,
        location: &Path,
    ) -> Result<(), OperationError> {
        let _turn = self.lock();
        let mut known = self.read()?;
        let text = location
            .to_str()
            .ok_or_else(|| OperationError::PathNotText {
                path: location.to_path_buf(),
            })?;
        known.insert(input.to_string(), text.to_owned());
        let bytes =
            serde_json::to_vec(&known).map_err(|source| OperationError::StateMalformed {
                path: self.path.clone(),
                source,
            })?;
        replace_file(&self.path, &bytes).map_err(|source| OperationError::State {
            path: self.path.clone(),
            source,
        })
    }

    /// The path `input` was loaded from, if the project remembers one.
    pub(crate) fn lookup(&self, input: InputIdentity) -> Result<Option<PathBuf>, OperationError> {
        let _turn = self.lock();
        Ok(self.read()?.get(&input.to_string()).map(PathBuf::from))
    }

    fn read(&self) -> Result<BTreeMap<String, String>, OperationError> {
        match fs::read(&self.path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|source| OperationError::StateMalformed {
                    path: self.path.clone(),
                    source,
                })
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
            Err(source) => Err(OperationError::State {
                path: self.path.clone(),
                source,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.turn.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
