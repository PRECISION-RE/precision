use std::fs;
use std::io;

use precision_transport::EndpointDirectory;

/// Cleanup of a fresh default endpoint directory belonging to one disposable project.
pub(crate) struct EndpointDirectoryCleanup<'a> {
    directory: &'a EndpointDirectory,
}

impl<'a> EndpointDirectoryCleanup<'a> {
    /// Refuses preexisting state before owning this test's exact directory.
    pub(crate) fn new(directory: &'a EndpointDirectory) -> Self {
        assert!(
            !directory.path().try_exists().unwrap(),
            "endpoint directory already exists: {}",
            directory.path().display()
        );
        Self { directory }
    }

    /// Removes the owned directory and propagates cleanup failure.
    pub(crate) fn close(self) -> io::Result<()> {
        self.remove()
    }

    fn remove(&self) -> io::Result<()> {
        match fs::remove_dir_all(self.directory.path()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
}

impl Drop for EndpointDirectoryCleanup<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.remove() {
            eprintln!(
                "endpoint directory {} cleanup failed: {error}",
                self.directory.path().display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unwinding_assertion_removes_only_the_owned_endpoint_directory() {
        let parent = tempfile::tempdir().unwrap();
        let sibling = parent.path().join("sibling");
        fs::write(&sibling, b"retained").unwrap();
        let directory = EndpointDirectory::chosen(parent.path(), parent.path()).unwrap();
        let path = directory.path().to_path_buf();
        let outcome = std::panic::catch_unwind(|| {
            let _cleanup = EndpointDirectoryCleanup::new(&directory);
            fs::create_dir(&path).unwrap();
            fs::write(path.join("endpoint.json"), b"disposable").unwrap();
            panic!("simulated assertion failure");
        });
        assert!(outcome.is_err());
        assert!(!path.try_exists().unwrap());
        assert_eq!(fs::read(sibling).unwrap(), b"retained");
    }
}
