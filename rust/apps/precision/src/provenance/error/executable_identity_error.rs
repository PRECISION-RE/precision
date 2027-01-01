use std::io;
use std::path::PathBuf;

use precision_bounded_text::TextValueError;
use thiserror::Error;

use crate::output::written;

#[cfg(windows)]
use crate::provenance::constants::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};

/// What the user does once the cause is lifted.
const AGAIN: &str = "then run the command again or restart the server";

/// Why the program cannot identify the executable it runs from.
#[derive(Debug, Error)]
pub(in crate::provenance) enum ExecutableIdentityError {
    /// The system does not name the executable of the process.
    #[cfg(not(target_os = "linux"))]
    #[error("the system does not name the executable of this process")]
    Locate(#[source] io::Error),
    /// The executable cannot be opened.
    #[error("{} cannot be opened", path.display())]
    Open {
        /// Path of the executable.
        path: PathBuf,
        /// Refusal of the system.
        #[source]
        source: io::Error,
    },
    /// The executable cannot be read to its end.
    #[error("{} cannot be read", path.display())]
    Read {
        /// Path of the executable.
        path: PathBuf,
        /// Refusal of the system.
        #[source]
        source: io::Error,
    },
    /// The executable gave no byte, and the digest of nothing would be the same for every build.
    #[error("{} holds no byte", path.display())]
    Empty {
        /// Path of the executable.
        path: PathBuf,
    },
    /// The digest is refused as an artifact identity.
    #[error("the digest of the executable is refused as an artifact identity")]
    Artifact(#[source] TextValueError),
    /// The link of the process to its executable cannot be followed.
    #[cfg(target_os = "linux")]
    #[error("the link of this process to its executable cannot be followed")]
    Link(#[source] io::Error),
    /// The memory map of the process cannot be read.
    #[cfg(target_os = "linux")]
    #[error("the memory map of this process cannot be read")]
    Mappings(#[source] io::Error),
    /// No mapping of the process holds the code of the program.
    #[cfg(target_os = "linux")]
    #[error("no mapping of this process holds the code of the program")]
    Unmapped,
    /// A dynamic loader started the program, so the link of the process names the loader.
    #[cfg(target_os = "linux")]
    #[error("{} was started through {}", program.display(), loader.display())]
    Loaded {
        /// Path of the program.
        program: PathBuf,
        /// Executable the system started.
        loader: PathBuf,
    },
}

impl ExecutableIdentityError {
    /// What the user does about this cause.
    pub(in crate::provenance) fn remedy(&self) -> String {
        match self {
            #[cfg(not(target_os = "linux"))]
            Self::Locate(_) => "run the program by the full path of its file".to_owned(),
            #[cfg(windows)]
            Self::Open { path, source } | Self::Read { path, source } if is_held(source) => {
                format!(
                    "close the program that holds {}, {AGAIN}",
                    written(path)
                )
            }
            Self::Open { path, source } if source.kind() == io::ErrorKind::PermissionDenied => {
                format!(
                    "give your account read access to {}, {AGAIN}",
                    written(path)
                )
            }
            Self::Open { path, .. } | Self::Read { path, .. } => {
                format!("restore a readable file at {}, {AGAIN}", written(path))
            }
            Self::Empty { path } => {
                format!(
                    "install or build the program again at {}, {AGAIN}",
                    written(path)
                )
            }
            Self::Artifact(_) => "report this defect of the program".to_owned(),
            #[cfg(target_os = "linux")]
            Self::Link(_) | Self::Mappings(_) => format!("mount /proc, {AGAIN}"),
            #[cfg(target_os = "linux")]
            Self::Unmapped => "run the program directly, outside a sandbox or an emulator that rewrites its memory map"
                .to_owned(),
            #[cfg(target_os = "linux")]
            Self::Loaded { program, loader } => format!(
                "run {} directly, not through {}",
                written(program),
                written(loader)
            ),
        }
    }
}

/// Whether another program keeps the file from being opened or read, while the file stands where it is.
#[cfg(windows)]
fn is_held(source: &io::Error) -> bool {
    matches!(
        source.raw_os_error(),
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_is_answered_by_closing_that_program() {
        use std::os::windows::fs::OpenOptionsExt;

        use super::super::super::opened_executable::OpenedExecutable;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("program");
        std::fs::write(&path, b"abc").unwrap();
        let _holder = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let refused = OpenedExecutable::at(&path, PathBuf::from("program")).unwrap_err();
        assert_eq!(
            refused.remedy(),
            "close the program that holds program, then run the command again or restart the server"
        );
    }

    #[test]
    fn a_denied_read_is_answered_by_the_access_that_is_missing() {
        let denied = ExecutableIdentityError::Open {
            path: PathBuf::from("program"),
            source: io::ErrorKind::PermissionDenied.into(),
        };
        assert_eq!(
            denied.remedy(),
            "give your account read access to program, then run the command again or restart the server"
        );
        let gone = ExecutableIdentityError::Open {
            path: PathBuf::from("program"),
            source: io::ErrorKind::NotFound.into(),
        };
        assert_eq!(
            gone.remedy(),
            "restore a readable file at program, then run the command again or restart the server"
        );
    }
}
