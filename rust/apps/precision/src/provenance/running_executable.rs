use std::error::Error;
use std::iter::successors;
use std::sync::{Mutex, OnceLock, PoisonError};

use precision_reproducibility::ArtifactIdentity;

use super::error::ExecutableIdentityError;
use super::opened_executable::OpenedExecutable;

/// The executable of this process, for its whole life.
static RUNNING: OnceLock<RunningExecutable> = OnceLock::new();

/// One executable: opened once, digested once.
#[derive(Debug)]
struct RunningExecutable(Mutex<Progress>);

/// How far the identification of an executable went.
#[derive(Debug)]
enum Progress {
    /// Opened, or refused at the opening; not digested.
    Opened(Result<OpenedExecutable, ExecutableIdentityError>),
    /// Digested, or refused and warned.
    Digested(Option<ArtifactIdentity>),
}

impl RunningExecutable {
    fn over(opened: Result<OpenedExecutable, ExecutableIdentityError>) -> Self {
        Self(Mutex::new(Progress::Opened(opened)))
    }

    /// The digest, taken by the first call and kept; `None` after one warning when there is none.
    fn artifact(&self) -> Option<ArtifactIdentity> {
        let mut progress = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let artifact = match std::mem::replace(&mut *progress, Progress::Digested(None)) {
            Progress::Digested(artifact) => artifact,
            Progress::Opened(opened) => opened
                .and_then(OpenedExecutable::artifact)
                .map_err(|error| warn_unidentified(&error))
                .ok(),
        };
        *progress = Progress::Digested(artifact.clone());
        artifact
    }
}

fn warn_unidentified(error: &ExecutableIdentityError) {
    let cause = successors(Some(error as &dyn Error), |&cause| cause.source())
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ");
    tracing::warn!(
        "the program cannot identify its own executable ({cause}), so it stores no analysis report and refuses \
         every search and list of a report: {}",
        error.remedy()
    );
}

fn running() -> &'static RunningExecutable {
    RUNNING.get_or_init(|| RunningExecutable::over(OpenedExecutable::of_this_process()))
}

/// Opens the executable of this process.
/// Called before anything else: a file put at its path afterwards is never taken for the running one.
pub(crate) fn open_running_executable() {
    running();
}

/// The artifact identity of the executable of this process, `None` when it cannot be identified.
pub(super) fn running_executable_artifact() -> Option<ArtifactIdentity> {
    running().artifact()
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;

    /// Log output a test reads back.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl Write for Log {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn two_identities_asked_in_one_process_are_the_one_digest() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("program");
        std::fs::write(&path, b"abc").unwrap();
        let running = RunningExecutable::over(OpenedExecutable::at(&path, path.clone()));
        let first = running.artifact().unwrap();
        std::fs::write(&path, b"other bytes").unwrap();
        assert_eq!(running.artifact(), Some(first));
    }

    #[test]
    fn an_executable_that_cannot_be_identified_is_warned_once_with_its_cause_and_remedy() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing");
        let running =
            RunningExecutable::over(OpenedExecutable::at(&missing, PathBuf::from("program")));
        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            assert_eq!(running.artifact(), None);
            assert_eq!(running.artifact(), None);
        });
        let written = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        assert_eq!(written.matches("WARN").count(), 1, "{written}");
        assert!(written.contains("program cannot be opened: "), "{written}");
        assert!(
            written.contains("restore a readable file at program"),
            "{written}"
        );
    }
}
