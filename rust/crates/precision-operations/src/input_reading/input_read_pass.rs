use std::fs::File;
use std::path::Path;

use precision_pass_host::{Pass, PassContext, PassIdentity, PassStop};
use precision_resource_bounds::{BoundDeclarations, BoundRole, ResourceBound};

use super::InputReadError;
use super::announced_size::AnnouncedSize;
use super::read_stream::read_stream;

/// Original file bytes admitted under the shared loading context.
#[derive(Debug, bon::Builder)]
pub(crate) struct InputReadPass<'a> {
    identity: PassIdentity,
    file: &'a File,
    path: &'a Path,
    /// The `input-size` bound of the run, which the buffer of the input never passes.
    input_size_limit: u64,
}

impl InputReadPass<'_> {
    pub(crate) fn declarations() -> BoundDeclarations {
        [ResourceBound::InputSize, ResourceBound::PassMemory]
            .into_iter()
            .map(|bound| (bound, BoundRole::Attestation))
            .collect()
    }
}

impl Pass for InputReadPass<'_> {
    type Output = Vec<u8>;

    fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    fn resource_declarations(&self) -> BoundDeclarations {
        Self::declarations()
    }

    fn run(
        &self,
        context: &PassContext,
    ) -> Result<std::ops::ControlFlow<(), Self::Output>, PassStop> {
        context.checkpoint()?;
        let metadata = self.file.metadata().map_err(|source| {
            PassStop::failed(InputReadError::Read {
                path: self.path.to_path_buf(),
                source,
            })
        })?;
        context.check_bound(ResourceBound::InputSize, metadata.len())?;
        let size = AnnouncedSize {
            length: metadata.len(),
            limit: self.input_size_limit,
        };
        read_stream(self.file, self.path, size, context).map(std::ops::ControlFlow::Continue)
    }
}
