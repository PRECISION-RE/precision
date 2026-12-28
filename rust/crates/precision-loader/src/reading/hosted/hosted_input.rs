use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_pass_host::{Pass, PassContext, PassHost, PassIdentity, PassTrigger};
use precision_reproducibility::ProviderReproducibility;
use precision_resource_bounds::BoundDeclarations;

use super::{HostedLoadError, LOAD_PASS_NAME, load_pass::LoadPass};
use crate::{LoadedImage, Loader};

/// Input bytes, image and provider origin from one accepted loader invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedInput {
    image: LoadedImage,
    bytes: Vec<u8>,
    origin: ProviderReproducibility,
    declarations: BoundDeclarations,
}

impl HostedInput {
    /// Loads owned input bytes through the selected provider and original pass context.
    ///
    /// A stopped source returns no loaded input.
    ///
    /// # Errors
    ///
    /// Returns the host refusal or the loader's disagreement with the actual input identity.
    pub fn load(
        host: &PassHost,
        loader: &dyn Loader,
        bytes: Vec<u8>,
        context: &PassContext,
    ) -> Result<ControlFlow<(), Self>, HostedLoadError> {
        let pass = LoadPass::builder()
            .identity(PassIdentity::built_in(LOAD_PASS_NAME)?)
            .loader(loader)
            .bytes(&bytes)
            .build();
        let ControlFlow::Continue(report) =
            host.run_with_context(&pass, PassTrigger::Requested, context, |context| {
                pass.run(context)
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let (image, origin, declarations) = report.into_output();
        let expected = InputIdentity::of_content(&bytes);
        if image.identity() != expected {
            return Err(HostedLoadError::ContentIdentity {
                expected,
                found: image.identity(),
            });
        }
        Ok(ControlFlow::Continue(Self {
            image,
            bytes,
            origin,
            declarations,
        }))
    }

    /// Image produced by the accepted loader.
    #[must_use]
    pub const fn image(&self) -> &LoadedImage {
        &self.image
    }

    /// Original input backing read by the loader.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Reproducibility origin of the invocation that produced the image.
    #[must_use]
    pub const fn origin(&self) -> &ProviderReproducibility {
        &self.origin
    }

    /// Original resource roles of the loading invocation.
    #[must_use]
    pub const fn declarations(&self) -> &BoundDeclarations {
        &self.declarations
    }
}
