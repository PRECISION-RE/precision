use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;
#[cfg(unix)]
use std::process::Command;
use std::process::Stdio;

use precision_version_control::VersionControlError;

use crate::repository::GixVersionControl;

impl GixVersionControl {
    /// The file of the hook `name`, `None` when the repository has no such hook.
    ///
    /// Hooks live in `core.hooksPath` when it is configured and in the `hooks` directory of the repository
    /// otherwise, as git looks for them.
    fn hook_path(&self, repo: &gix::Repository, name: &str) -> Option<PathBuf> {
        let configured = repo
            .config_snapshot()
            .trusted_path("core.hooksPath")
            .ok()
            .flatten();
        let directory = match configured {
            Some(path) if path.is_absolute() => path,
            Some(path) => self.root.join(path),
            None => repo.git_dir().join("hooks"),
        };
        let path = directory.join(name);
        fs::metadata(&path)
            .is_ok_and(|metadata| metadata.is_file())
            .then_some(path)
    }

    /// Runs the hook `name` with `arguments` in the working tree, as git does; a repository without that hook
    /// runs nothing.
    ///
    /// # Errors
    ///
    /// [`VersionControlError::HookRefused`] when the hook exits with a failure status, and
    /// [`VersionControlError::HookFailed`] when it cannot be started.
    pub(crate) fn run_hook(
        &self,
        repo: &gix::Repository,
        name: &str,
        arguments: &[&OsStr],
    ) -> Result<(), VersionControlError> {
        let Some(path) = self.hook_path(repo, name) else {
            return Ok(());
        };
        #[cfg(unix)]
        let mut command = Command::new(&path);
        #[cfg(not(unix))]
        let mut command = {
            let mut shell = gix::path::env::shell_command();
            shell.arg(&path);
            shell
        };
        let output = command
            .args(arguments)
            .current_dir(&self.root)
            .env("GIT_DIR", repo.git_dir())
            .env("GIT_WORK_TREE", &self.root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|source| VersionControlError::HookFailed {
                hook: name.to_owned(),
                source,
            })?;
        if output.status.success() {
            return Ok(());
        }
        let mut printed = String::from_utf8_lossy(&output.stdout).into_owned();
        printed.push_str(&String::from_utf8_lossy(&output.stderr));
        Err(VersionControlError::HookRefused {
            hook: name.to_owned(),
            status: output.status.code(),
            output: printed.trim().to_owned(),
        })
    }
}
