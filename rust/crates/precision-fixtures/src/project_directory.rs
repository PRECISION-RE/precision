use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use precision_binary_model::InputIdentity;
use precision_project_format::constants::LOCAL_STATE_DIRECTORY;
use precision_version_control_gix::{GixVersionControl, RepositorySetup};

use crate::small_image::small_image;

/// A temporary project directory holding a git repository with a local identity and signing turned off.
#[derive(Debug)]
pub struct ProjectDirectory {
    directory: tempfile::TempDir,
}

impl ProjectDirectory {
    /// A new directory with a repository set up the way Precision sets one up.
    #[must_use]
    pub fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        drop(
            GixVersionControl::initialize(
                directory.path(),
                &RepositorySetup::new("precision merge-driver", LOCAL_STATE_DIRECTORY),
            )
            .unwrap(),
        );
        let mut config = fs::OpenOptions::new()
            .append(true)
            .open(directory.path().join(".git").join("config"))
            .unwrap();
        writeln!(
            config,
            "[user]\n\tname = Test Person\n\temail = test@example.test\n[commit]\n\tgpgsign = false"
        )
        .unwrap();
        Self { directory }
    }

    /// The root of the project.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.directory.path()
    }

    /// Writes the small image under `name` in the directory and returns its path and its identity.
    #[must_use]
    pub fn write_small_image(&self, name: &str) -> (PathBuf, InputIdentity) {
        let bytes = small_image();
        let path = self.root().join(name);
        fs::write(&path, &bytes).unwrap();
        (path, InputIdentity::of_content(&bytes))
    }

    /// Runs the stock git executable in the project, as a test oracle only, and returns what it printed.
    #[must_use]
    pub fn git(&self, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .args(arguments)
            .current_dir(self.root())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("the git executable must be available as the test oracle");
        assert!(
            output.status.success(),
            "git {arguments:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
}

impl Default for ProjectDirectory {
    fn default() -> Self {
        Self::new()
    }
}
