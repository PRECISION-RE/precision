use cargo_metadata::MetadataCommand;

use super::error::BindingsRegisterError;
use super::member_dependencies::MemberDependencies;
use crate::cargo::CargoRunner;
use crate::workspace::WorkspaceFiles;

/// Direct dependencies each workspace member declares, as its manifest states them.
///
/// The declarations are exact: a registered crate reached only through a third-party
/// dependency does not appear in them.
///
/// # Errors
///
/// [`BindingsRegisterError::Metadata`] when the workspace metadata cannot be read.
pub(super) fn read_member_dependencies(
    runner: &CargoRunner,
    files: &WorkspaceFiles,
) -> Result<Vec<MemberDependencies>, BindingsRegisterError> {
    let metadata = MetadataCommand::new()
        .cargo_path(runner.program())
        .manifest_path(files.manifest())
        .no_deps()
        .exec()?;
    Ok(metadata
        .workspace_packages()
        .into_iter()
        .map(|member| MemberDependencies {
            member: member.name.to_string(),
            dependencies: member
                .dependencies
                .iter()
                .map(|dependency| dependency.name.clone())
                .collect(),
        })
        .collect())
}
