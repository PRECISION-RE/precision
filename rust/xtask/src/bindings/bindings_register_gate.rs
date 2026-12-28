use super::bindings_register::BindingsRegister;
use super::error::BindingsRegisterError;
use super::member_dependency_reader::read_member_dependencies;
use super::register_report::RegisterReport;
use crate::cargo::CargoRunner;
use crate::workspace::WorkspaceFiles;

/// Register gate: workspace members depend directly on a binding crate only when listed for it.
#[derive(Debug)]
pub struct BindingsRegisterGate<'a> {
    files: &'a WorkspaceFiles,
    runner: &'a CargoRunner,
}

impl<'a> BindingsRegisterGate<'a> {
    /// Gate of the workspace described by `files`, reaching cargo through `runner`.
    #[must_use]
    pub const fn new(files: &'a WorkspaceFiles, runner: &'a CargoRunner) -> Self {
        Self { files, runner }
    }

    /// Checks the direct dependencies of every workspace member against the register.
    ///
    /// # Errors
    ///
    /// [`BindingsRegisterError`] when the register or the workspace metadata cannot be read.
    pub fn run(&self) -> Result<RegisterReport, BindingsRegisterError> {
        let register = BindingsRegister::read(&self.files.bindings_register())?;
        let members = read_member_dependencies(self.runner, self.files)?;
        Ok(RegisterReport::assess(&register, &members))
    }
}
