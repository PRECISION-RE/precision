use std::fs::File;
use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use precision_attribution::AttributionRecord;
use precision_binary_model::InputIdentity;
use precision_loader::{HostedInput, HostedLoadError};
use precision_pass_host::{Deadline, Pass, PassContext, PassIdentity, PassTrigger};
use precision_project::constants::LOCAL_STATE_DIRECTORY;
use precision_resource_bounds::{BoundRole, ResourceBound, ResourceRunOwner};
use precision_store::Store;
use precision_version_control::VersionControl;

use super::Operations;
use crate::constants::READ_INPUT_PASS_NAME;
use crate::error::OperationError;
use crate::input_reading::InputReadPass;
use crate::loaded_input::LoadedInput;

/// The bytes of an input file and the resource run and pass they were read under.
type ReadInput = (Vec<u8>, ResourceRunOwner, PassContext);

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Loads the file at `path` as an input of the project.
    /// A nested source stop returns `ControlFlow::Break` without a loaded result.
    ///
    /// The loader runs as a pass.
    /// The project attributes newly registered inputs to `who` and retains their file locations.
    ///
    /// # Errors
    ///
    /// [`OperationError`] for bounded file reads, loader or host refusal, or project registration failure.
    pub fn load_input(
        &self,
        path: &Path,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), Arc<LoadedInput>>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // Refused before the input is recorded as one of the project.
        self.project.refuse_received_state()?;
        let ControlFlow::Continue(loaded) = self.load_file(path, None)? else {
            return Ok(ControlFlow::Break(()));
        };
        let loaded = Arc::new(loaded);
        let identity = loaded.image().identity();
        // The registration and the retained location are one change: a cancelled call makes neither.
        if precision_pass_host::commit_call_change().is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if !self.project.manifest()?.inputs().contains(&identity)
            && self
                .project
                .add_input(identity, self.tracked(who))?
                .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        self.locations.record(&self.project, identity, path)?;
        self.images().insert(identity, Arc::clone(&loaded));
        Ok(ControlFlow::Continue(loaded))
    }

    /// The loaded input with the identity `input`.
    ///
    /// An uncaptured input is reloaded from its retained location after exact content-identity validation.
    /// A nested source stop returns `ControlFlow::Break` without accessing the input.
    ///
    /// # Errors
    ///
    /// [`OperationError::InputNotLoaded`] when the project knows no file for the identity,
    /// [`OperationError::InputFileChanged`] when the file holds other content now, and the errors of loading.
    pub fn image(
        &self,
        input: InputIdentity,
    ) -> Result<ControlFlow<(), Arc<LoadedInput>>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        // Every pass starts here and records itself in the local state.
        self.refuse_changed_state()?;
        if let Some(loaded) = self.images().get(&input) {
            return Ok(ControlFlow::Continue(Arc::clone(loaded)));
        }
        let path = self
            .locations
            .lookup(&self.project, input)?
            .ok_or(OperationError::InputNotLoaded { input })?;
        let ControlFlow::Continue(loaded) = self.load_file(&path, Some(input))? else {
            return Ok(ControlFlow::Break(()));
        };
        let loaded = Arc::new(loaded);
        self.images().insert(input, Arc::clone(&loaded));
        Ok(ControlFlow::Continue(loaded))
    }

    /// Asks the repositories again when the entry of the local state is no longer the one the opening saw: a pull can
    /// put a link there while a session is open. The entry is looked at without following.
    fn refuse_changed_state(&self) -> Result<(), OperationError> {
        let state = self.project.root().join(LOCAL_STATE_DIRECTORY);
        if std::fs::read_link(state).ok() != self.state_link {
            self.project.refuse_received_state()?;
        }
        Ok(())
    }

    /// Reads and loads one file under a shared resource run and deadline.
    fn load_file(
        &self,
        path: &Path,
        expected: Option<InputIdentity>,
    ) -> Result<ControlFlow<(), LoadedInput>, OperationError> {
        let unreadable = |source| OperationError::InputUnreadable {
            path: path.to_path_buf(),
            source,
        };
        let file = File::open(path).map_err(unreadable)?;
        let mut declarations = InputReadPass::declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let owner = ResourceRunOwner::builder()
            .bounds(&self.bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_with(
                self.project.clock(),
                self.bounds.pass_time_budget(),
            ))
            .build();
        context.resources().check(
            ResourceBound::InputSize,
            file.metadata().map_err(unreadable)?.len(),
        )?;
        let ControlFlow::Continue((bytes, loading_owner, loading_context)) =
            self.read_input(&file, path, &context)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if let Some(expected) = expected {
            let found = InputIdentity::of_content(&bytes);
            if found != expected {
                return Err(OperationError::InputFileChanged {
                    path: path.to_path_buf(),
                    expected,
                    found,
                });
            }
        }
        let ControlFlow::Continue(loaded) = self.load_bytes(bytes, &loading_context)? else {
            return Ok(ControlFlow::Break(()));
        };
        loading_owner.validate_publication()?;
        owner.validate_publication()?;
        Ok(ControlFlow::Continue(loaded))
    }

    /// Contains provider declaration and file reading before returning the shared loading scope.
    fn read_input(
        &self,
        file: &File,
        path: &Path,
        context: &PassContext,
    ) -> Result<ControlFlow<(), ReadInput>, OperationError> {
        let pass = InputReadPass::builder()
            .identity(PassIdentity::built_in(READ_INPUT_PASS_NAME)?)
            .file(file)
            .path(path)
            .input_size_limit(self.bounds.limit(ResourceBound::InputSize))
            .build();
        Ok(self
            .host
            .run_with_context(&pass, PassTrigger::Requested, context, |context| {
                let mut declarations = self.parts.loader().resource_declarations();
                declarations.extend(&InputReadPass::declarations());
                declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
                let owner = ResourceRunOwner::builder()
                    .bounds(&self.bounds)
                    .declarations(&declarations)
                    .build();
                let context = context.with_resources(owner.resources());
                let ControlFlow::Continue(bytes) = pass.run(&context)? else {
                    return Ok(ControlFlow::Break(()));
                };
                owner.validate_publication()?;
                Ok(ControlFlow::Continue((bytes, owner, context)))
            })?
            .map_continue(precision_pass_host::PassReport::into_output))
    }

    /// Loads `bytes` through the loader as a pass.
    fn load_bytes(
        &self,
        bytes: Vec<u8>,
        context: &PassContext,
    ) -> Result<ControlFlow<(), LoadedInput>, OperationError> {
        HostedInput::load(&self.host, self.parts.loader(), bytes, context)
            .map(|flow| flow.map_continue(LoadedInput::from_hosted))
            .map_err(|error| match error {
                HostedLoadError::Name(cause) => cause.into(),
                HostedLoadError::Pass(cause) => cause.into(),
                HostedLoadError::ContentIdentity { expected, found } => {
                    OperationError::LoadedImageIdentity { expected, found }
                }
            })
    }
}
