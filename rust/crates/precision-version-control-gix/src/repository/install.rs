use std::io::{self, Write};
use std::path::Path;

use gix::bstr::BStr;
use gix::lock::acquire::Fail;
use precision_version_control::{MergeDriverRegistration, VersionControlError};

use super::gix_version_control::GixVersionControl;
use super::merge_driver_plan::MergeDriverPlan;
use super::repository_setup::RepositorySetup;
use crate::constants::{
    ATTRIBUTES_FILE, ATTRIBUTES_LINE, IGNORE_DIRECTORY_SUFFIX, IGNORE_FILE, MERGE_DRIVER_ARGUMENTS,
    MERGE_DRIVER_DESCRIPTION, MERGE_DRIVER_NAME,
};

impl GixVersionControl {
    /// Adds to the repository what git needs to treat the project tree as Precision does.
    pub(crate) fn install(&self, setup: &RepositorySetup) -> Result<(), VersionControlError> {
        let ignore_line = format!("{}{IGNORE_DIRECTORY_SUFFIX}", setup.local_state_directory());
        // The lock of git writes to where a link leads, so each file is looked at just before.
        let ignore = precision_no_follow::hold(&self.root, IGNORE_FILE)?;
        Self::ensure_line(&ignore, &ignore_line)?;
        let attributes = precision_no_follow::hold(&self.root, ATTRIBUTES_FILE)?;
        Self::ensure_line(&attributes, ATTRIBUTES_LINE)?;
        self.merge_driver_registration(setup.merge_driver_command())
            .map(|_| ())
    }

    /// Appends `line` to the file at `path`, creating the file, unless one of its lines already is `line`.
    ///
    /// The file is rewritten under its lock file, so a held lock refuses the write and a crash keeps the old content.
    fn ensure_line(path: &Path, line: &str) -> Result<(), VersionControlError> {
        if Self::with_line(&Self::read_text(path)?, line).is_none() {
            return Ok(());
        }
        let mut lock = gix::lock::File::acquire_to_update_resource(
            path,
            Fail::Immediately,
            None,
            gix::fs::SharedPermissions::Umask,
        )
        .map_err(|error| VersionControlError::git("lock a project file", error))?;
        let Some(updated) = Self::with_line(&Self::read_text(path)?, line) else {
            return Ok(());
        };
        lock.with_mut(|file| file.write_all(updated.as_bytes()))
            .map_err(|source| VersionControlError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        lock.commit().map_err(|error| VersionControlError::Io {
            path: path.to_path_buf(),
            source: error.error,
        })?;
        Ok(())
    }

    /// The text of `path`, empty when the file does not exist.
    fn read_text(path: &Path) -> Result<String, VersionControlError> {
        match precision_no_follow::open_file(path).and_then(io::read_to_string) {
            Ok(text) => Ok(text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(source) => Err(VersionControlError::Io {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    /// `current` with `line` appended, `None` when one of its lines already is `line`.
    fn with_line(current: &str, line: &str) -> Option<String> {
        if current.lines().any(|existing| existing.trim() == line) {
            return None;
        }
        let mut updated = current.to_owned();
        if !updated.is_empty() && !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push_str(line);
        updated.push('\n');
        Some(updated)
    }

    /// Ensures the merge driver entry of the configuration of this repository only names `merge_driver_command`.
    ///
    /// An entry that is Precision's own, with the description and a driver that runs the same subcommand, is
    /// rewritten when it names another program. Any other entry is kept as it is.
    ///
    /// The configuration is read first and written only when it must change. A write takes git's configuration lock,
    /// decides again on the locked content, and replaces the file by rename, so an interleaved writer is not lost.
    pub(crate) fn merge_driver_registration(
        &self,
        merge_driver_command: &str,
    ) -> Result<MergeDriverRegistration, VersionControlError> {
        let repo = self.repo();
        let path = repo.git_dir().join("config");
        let config =
            gix::config::File::from_path_no_includes(path.clone(), gix::config::Source::Local)
                .map_err(|error| {
                    VersionControlError::git("read the repository configuration", error)
                })?;
        if let MergeDriverPlan::Keep(outcome) = Self::plan(&config, merge_driver_command) {
            return Ok(outcome);
        }
        let mut transaction = repo.config_file_mut(path.clone()).map_err(|error| {
            VersionControlError::git("lock the repository configuration", error)
        })?;
        let outcome = match Self::plan(&transaction, merge_driver_command) {
            MergeDriverPlan::Keep(outcome) => return Ok(outcome),
            MergeDriverPlan::Write(outcome) => outcome,
        };
        let expected = format!("{merge_driver_command} {MERGE_DRIVER_ARGUMENTS}");
        for (key, value) in [
            ("name", MERGE_DRIVER_DESCRIPTION),
            ("driver", expected.as_str()),
        ] {
            transaction
                .set_raw_value_by("merge", Some(BStr::new(MERGE_DRIVER_NAME)), key, value)
                .map_err(|error| VersionControlError::git("set the merge driver", error))?;
        }
        transaction.commit().map_err(|error| {
            VersionControlError::git("write the repository configuration", error)
        })?;
        Ok(outcome)
    }

    /// What the merge driver entry of `config` requires, from its own content.
    fn plan(config: &gix::config::File, merge_driver_command: &str) -> MergeDriverPlan {
        let name = Self::driver_value(config, "name");
        let driver = Self::driver_value(config, "driver");
        let expected = format!("{merge_driver_command} {MERGE_DRIVER_ARGUMENTS}");
        let own_name = name
            .as_deref()
            .is_none_or(|name| name == MERGE_DRIVER_DESCRIPTION);
        let own_driver = driver
            .as_deref()
            .is_none_or(|driver| Self::is_precision_driver(driver, merge_driver_command));
        if !(own_name && own_driver) {
            return MergeDriverPlan::Keep(MergeDriverRegistration::Customised {
                driver: driver.unwrap_or_default(),
            });
        }
        match (name.as_deref(), driver) {
            (_, None) => MergeDriverPlan::Write(MergeDriverRegistration::Registered),
            (Some(MERGE_DRIVER_DESCRIPTION), Some(current)) if current == expected => {
                MergeDriverPlan::Keep(MergeDriverRegistration::Current)
            }
            (_, Some(previous)) => {
                MergeDriverPlan::Write(MergeDriverRegistration::Refreshed { previous })
            }
        }
    }

    /// The value of the key `key` of the merge driver entry, `None` when the entry has none.
    fn driver_value(config: &gix::config::File, key: &str) -> Option<String> {
        config
            .string_by("merge", Some(BStr::new(MERGE_DRIVER_NAME)), key)
            .map(|value| value.to_string())
    }

    /// Whether `driver` runs the subcommand of `merge_driver_command` with the placeholders of the merge.
    ///
    /// The program in front of the subcommand is ignored, so a moved binary is recognised as Precision's own.
    fn is_precision_driver(driver: &str, merge_driver_command: &str) -> bool {
        let subcommand = merge_driver_command.rsplit(' ').next().unwrap_or_default();
        driver.ends_with(&format!(" {subcommand} {MERGE_DRIVER_ARGUMENTS}"))
    }
}
