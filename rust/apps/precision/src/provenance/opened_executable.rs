use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind};
use std::path::{Path, PathBuf};

use precision_binary_model::InputIdentityHasher;
use precision_build_provenance::constants::EXECUTABLE_ARTIFACT_NAMESPACE;
use precision_reproducibility::ArtifactIdentity;

use super::constants::DIGEST_BLOCK_BYTES;
use super::error::ExecutableIdentityError;

/// An executable open for reading, until its digest is taken.
#[derive(Debug)]
pub(super) struct OpenedExecutable {
    file: File,
    path: PathBuf,
}

impl OpenedExecutable {
    /// The executable of this process.
    /// The handle keeps reading it when its file is renamed and another one takes its name.
    #[cfg(not(target_os = "linux"))]
    pub(super) fn of_this_process() -> Result<Self, ExecutableIdentityError> {
        let path = std::env::current_exe().map_err(ExecutableIdentityError::Locate)?;
        Self::at(&path, path.clone())
    }

    /// The executable of this process, reached through the link of the system, renamed or removed as it may be.
    #[cfg(target_os = "linux")]
    pub(super) fn of_this_process() -> Result<Self, ExecutableIdentityError> {
        let program = super::loaded_program::own_program()?;
        Self::at(Path::new(super::constants::SELF_EXECUTABLE), program)
    }

    /// Opens the executable through `link`; a refusal names it `path`.
    pub(super) fn at(link: &Path, path: PathBuf) -> Result<Self, ExecutableIdentityError> {
        match File::open(link) {
            Ok(file) => Ok(Self { file, path }),
            Err(source) => Err(ExecutableIdentityError::Open { path, source }),
        }
    }

    /// The artifact identity of the SHA-256 of the executable.
    /// Consumes the handle: a second read would start at its end and give the digest of nothing.
    pub(super) fn artifact(self) -> Result<ArtifactIdentity, ExecutableIdentityError> {
        let Self { file, path } = self;
        let mut reader = BufReader::with_capacity(DIGEST_BLOCK_BYTES, file);
        let mut hash = InputIdentityHasher::new();
        let mut holds_a_byte = false;
        loop {
            match reader.fill_buf() {
                Ok([]) => break,
                Ok(block) => {
                    hash.update(block);
                    let taken = block.len();
                    reader.consume(taken);
                    holds_a_byte = true;
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(source) => return Err(ExecutableIdentityError::Read { path, source }),
            }
        }
        if !holds_a_byte {
            return Err(ExecutableIdentityError::Empty { path });
        }
        ArtifactIdentity::new(format!("{EXECUTABLE_ARTIFACT_NAMESPACE}:{}", hash.finish()))
            .map_err(ExecutableIdentityError::Artifact)
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::InputIdentity;

    use super::*;

    const ABC_ARTIFACT: &str = "precision.executable.sha256.v1:\
        ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn file_of(directory: &Path, bytes: &[u8]) -> PathBuf {
        let path = directory.join("program");
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn a_file_renamed_after_the_opening_is_digested_and_not_the_one_put_at_its_name() {
        let directory = tempfile::tempdir().unwrap();
        let path = file_of(directory.path(), b"abc");
        let opened = OpenedExecutable::at(&path, path.clone()).unwrap();
        std::fs::rename(&path, directory.path().join("renamed")).unwrap();
        std::fs::write(&path, b"other bytes").unwrap();
        assert_eq!(opened.artifact().unwrap().as_str(), ABC_ARTIFACT);
    }

    #[test]
    fn a_file_of_several_blocks_is_digested_whole() {
        let directory = tempfile::tempdir().unwrap();
        let bytes = vec![b'a'; DIGEST_BLOCK_BYTES * 2 + 1];
        let path = file_of(directory.path(), &bytes);
        let artifact = OpenedExecutable::at(&path, path.clone())
            .unwrap()
            .artifact()
            .unwrap();
        assert_eq!(
            artifact.as_str(),
            format!(
                "{EXECUTABLE_ARTIFACT_NAMESPACE}:{}",
                InputIdentity::of_content(&bytes)
            )
        );
    }

    #[test]
    fn an_empty_file_gives_no_identity() {
        let directory = tempfile::tempdir().unwrap();
        let path = file_of(directory.path(), b"");
        let refused = OpenedExecutable::at(&path, path.clone())
            .unwrap()
            .artifact();
        assert!(matches!(
            refused,
            Err(ExecutableIdentityError::Empty { path: named }) if named == path
        ));
    }
}
