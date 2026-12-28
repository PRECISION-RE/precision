use std::fs;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Arg, ArgMatches, Command};
use precision_project_format::{FileMerge, MergeError, read_bounded, replace_file};
use precision_resource_bounds::ResourceBounds;

use crate::application::Application;
use crate::arguments::GlobalArguments;
use crate::constants::{
    MERGE_BASE_ARGUMENT, MERGE_CONFLICT_CODE, MERGE_DRIVER_COMMAND, MERGE_DRIVER_FAILURE_CODE,
    MERGE_OURS_ARGUMENT, MERGE_PATH_ARGUMENT, MERGE_THEIRS_ARGUMENT,
};
use crate::error::{ApplicationError, MergeStage};
use crate::output;

/// The command git runs to merge a file of the project tree.
///
/// Git hands it the three versions as files and the path of the file; the merged file replaces ours. The merge is
/// the claim-level merge of the project format, the one a merge in process makes: a claim both sides kept is kept,
/// one side's change stands when the other left it, and a claim both changed differently leaves a conflict. A
/// conflict exits with the conflict code, which git reads as an unresolved merge. A refusal of an input or of the
/// result, and a failure, exit with the failure code, which git reads as a failed merge, and describe the refused
/// step on standard error.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MergeDriverCommand;

impl MergeDriverCommand {
    /// The definition of the command.
    pub(crate) fn definition() -> Command {
        Command::new(MERGE_DRIVER_COMMAND)
            .about("Merge a file of the project tree; run by git, not by hand")
            .arg(
                Arg::new(MERGE_BASE_ARGUMENT)
                    .required(true)
                    .help("Common ancestor"),
            )
            .arg(
                Arg::new(MERGE_OURS_ARGUMENT)
                    .required(true)
                    .help("Our version, which receives the result"),
            )
            .arg(
                Arg::new(MERGE_THEIRS_ARGUMENT)
                    .required(true)
                    .help("Their version"),
            )
            .arg(
                Arg::new(MERGE_PATH_ARGUMENT)
                    .required(true)
                    .help("Path of the file in the project"),
            )
    }

    /// Merges the three versions named by `matches` and writes the result over ours.
    ///
    /// `globals` is the outcome of reading the configuration of this invocation: a failure there is a refusal of the
    /// merge like any other, and exits with the failure code.
    pub(crate) fn run(
        globals: Result<GlobalArguments, ApplicationError>,
        matches: &ArgMatches,
    ) -> ExitCode {
        let project_path = Self::argument(matches, MERGE_PATH_ARGUMENT);
        let outcome = globals.and_then(|globals| {
            panic::catch_unwind(AssertUnwindSafe(|| {
                Self::merge(&globals, matches, &project_path)
            }))
            .unwrap_or_else(|_| {
                Err(ApplicationError::MergePanicked {
                    project_path: project_path.clone(),
                })
            })
        });
        match outcome {
            Ok(code) => code,
            Err(error) => {
                output::failure(&Application::describe(&error));
                ExitCode::from(MERGE_DRIVER_FAILURE_CODE)
            }
        }
    }

    /// Merges the three versions named by `matches`, writes the result over ours and returns the exit code of a merge
    /// that was carried out, a conflict or a clean merge.
    fn merge(
        globals: &GlobalArguments,
        matches: &ArgMatches,
        project_path: &str,
    ) -> Result<ExitCode, ApplicationError> {
        let bounds = *globals.settings.bounds();
        let ours_path = PathBuf::from(Self::argument(matches, MERGE_OURS_ARGUMENT));
        let base = Self::read(
            MergeStage::Base,
            project_path,
            Path::new(&Self::argument(matches, MERGE_BASE_ARGUMENT)),
            &bounds,
        )?;
        let ours = Self::read(MergeStage::Ours, project_path, &ours_path, &bounds)?;
        let theirs = Self::read(
            MergeStage::Theirs,
            project_path,
            Path::new(&Self::argument(matches, MERGE_THEIRS_ARGUMENT)),
            &bounds,
        )?;
        let merged = FileMerge::merge(project_path, &base, &ours, &theirs, &bounds)
            .map_err(|error| Self::merge_refused(project_path, error))?;
        replace_file(&ours_path, merged.bytes()).map_err(|source| {
            Self::refused(
                MergeStage::Result,
                project_path,
                ApplicationError::Io {
                    path: ours_path.clone(),
                    source,
                },
            )
        })?;
        Ok(if merged.conflicted() {
            ExitCode::from(MERGE_CONFLICT_CODE)
        } else {
            ExitCode::SUCCESS
        })
    }

    /// The value of the argument `name` of `matches`.
    fn argument(matches: &ArgMatches, name: &str) -> String {
        matches.get_one::<String>(name).cloned().unwrap_or_default()
    }

    /// The refusal of the merge of `project_path`, at the version the merge error names, or at the claim merge.
    fn merge_refused(project_path: &str, error: MergeError) -> ApplicationError {
        let stage = match &error {
            MergeError::Entity { side, .. } | MergeError::Manifest { side, .. } => {
                MergeStage::from(*side)
            }
            _ => MergeStage::Merge,
        };
        Self::refused(stage, project_path, error.into())
    }

    /// The refusal of `source` for the step `stage` of the merge of `project_path`.
    fn refused(
        stage: MergeStage,
        project_path: &str,
        source: ApplicationError,
    ) -> ApplicationError {
        ApplicationError::MergeRefused {
            project_path: project_path.to_owned(),
            stage,
            source: Box::new(source),
        }
    }

    /// A version of the file of the project tree at `path`, refused under `stage` when it cannot be read.
    fn read(
        stage: MergeStage,
        project_path: &str,
        path: &Path,
        bounds: &ResourceBounds,
    ) -> Result<Vec<u8>, ApplicationError> {
        Self::version(path, bounds).map_err(|error| Self::refused(stage, project_path, error))
    }

    /// A version of a file; a file git left empty or removed is a version without content.
    fn version(path: &Path, bounds: &ResourceBounds) -> Result<Vec<u8>, ApplicationError> {
        if !path.exists() {
            return Ok(Vec::new());
        }
        if fs::metadata(path).is_ok_and(|metadata| metadata.len() == 0) {
            return Ok(Vec::new());
        }
        Ok(read_bounded(path, bounds)?)
    }
}
