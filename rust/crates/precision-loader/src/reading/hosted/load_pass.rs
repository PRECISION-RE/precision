use precision_pass_host::{Pass, PassContext, PassIdentity, PassStop};

use crate::{LoadError, LoadedImage, Loader};

/// The pass that loads an input through a loader, so that a loader that panics or runs too long fails alone.
#[derive(Debug)]
pub(super) struct LoadPass<'a> {
    identity: PassIdentity,
    loader: &'a dyn Loader,
    bytes: &'a [u8],
}

#[bon::bon]
impl<'a> LoadPass<'a> {
    /// The pass `identity` that loads `bytes` through `loader`.
    #[builder]
    pub(super) fn new(identity: PassIdentity, loader: &'a dyn Loader, bytes: &'a [u8]) -> Self {
        Self {
            identity,
            loader,
            bytes,
        }
    }
}

impl Pass for LoadPass<'_> {
    fn resource_declarations(&self) -> precision_resource_bounds::BoundDeclarations {
        self.loader.resource_declarations()
    }

    type Output = (
        LoadedImage,
        precision_reproducibility::ProviderReproducibility,
        precision_resource_bounds::BoundDeclarations,
    );

    fn identity(&self) -> &PassIdentity {
        &self.identity
    }

    fn run(
        &self,
        context: &PassContext,
    ) -> Result<std::ops::ControlFlow<(), Self::Output>, PassStop> {
        context.checkpoint()?;
        let origin = self.loader.reproducibility();
        let image =
            self.loader
                .load_in_context(self.bytes, context)
                .map_err(|error| match error {
                    LoadError::Context(stop) => stop,
                    LoadError::Bound(bound) => PassStop::Bound(bound),
                    other => PassStop::failed(other),
                })?;
        Ok(std::ops::ControlFlow::Continue((
            image,
            origin,
            context.resources().declarations(),
        )))
    }
}
