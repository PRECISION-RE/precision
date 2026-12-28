use std::fs::File;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

/// Private record staging whose guards close before observable directory cleanup.
pub(crate) struct RecordStagingDirectory((Vec<File>, PathBuf));

impl RecordStagingDirectory {
    /// Owns a private staging directory through publication.
    pub(crate) fn new(directory: TempDir) -> Self {
        Self((Vec::new(), directory.keep()))
    }

    /// Staging location available until cleanup.
    pub(crate) fn path(&self) -> &Path {
        &self.0.1
    }

    /// Pins a directory object until staging cleanup.
    pub(crate) fn retain(&mut self, guard: File) {
        self.0.0.push(guard);
    }
}

impl Drop for RecordStagingDirectory {
    fn drop(&mut self) {
        drop(std::mem::take(&mut self.0.0));
        let path = self.path();
        if let Err(source) = std::fs::remove_dir_all(path) {
            tracing::warn!(
                %source,
                path = %path.display(),
                "endpoint record staging directory could not be removed"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::io::{self, Write};
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::{Arc, Mutex};

    use super::RecordStagingDirectory;
    use crate::constants::{FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE};

    #[derive(Clone, Default)]
    struct CapturedLogs(Arc<Mutex<Vec<u8>>>);

    impl Write for CapturedLogs {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn cleanup_releases_owned_guards_before_removing_the_directory() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().to_path_buf();
        let mut staging = RecordStagingDirectory::new(temporary);
        staging.retain(
            OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(staging.path())
                .unwrap(),
        );

        drop(staging);

        assert!(!path.exists(), "{path:?}");
    }

    #[test]
    fn a_cleanup_failure_emits_its_path_and_source() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().to_path_buf();
        let external_guard = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(&path)
            .unwrap();
        let capture = CapturedLogs::default();
        let writer = capture.clone();
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_writer(move || writer.clone())
            .finish();

        tracing::subscriber::with_default(subscriber, || {
            drop(RecordStagingDirectory::new(temporary));
        });

        assert!(path.exists());
        let output = capture.0.lock().unwrap();
        let output = String::from_utf8_lossy(&output);
        assert!(
            output.contains("endpoint record staging directory could not be removed"),
            "{output}"
        );
        assert!(output.contains(&path.display().to_string()), "{output}");
        assert!(output.contains("source="), "{output}");
        drop(external_guard);
        std::fs::remove_dir_all(path).unwrap();
    }
}
