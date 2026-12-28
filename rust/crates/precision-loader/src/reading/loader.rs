use std::fmt::Debug;

use precision_pass_host::{Deadline, PassContext};
use precision_resource_bounds::{
    BoundDeclarations, BoundRole, ResourceBound, ResourceBounds, ResourceRunOwner,
};

use super::error::LoadError;
use crate::image::LoadedImage;

/// Reads the image an input describes.
///
/// Malformed input returns typed errors.
/// Implementations admit input sizes and counts through the shared checked context before allocation.
pub trait Loader: Debug + Send + Sync {
    /// Resource roles of the provider's complete loading path.
    fn resource_declarations(&self) -> BoundDeclarations {
        BoundDeclarations::default()
    }
    /// Complete immutable semantic attestation; unidentified implementations run uncached.
    fn reproducibility(&self) -> precision_reproducibility::ProviderReproducibility {
        precision_reproducibility::ProviderReproducibility::default()
    }

    /// The image described by `input`, the complete bytes of the file.
    ///
    /// # Errors
    ///
    /// [`LoadError`] naming the part of the image that is refused and why.
    fn load(&self, input: &[u8], bounds: &ResourceBounds) -> Result<LoadedImage, LoadError> {
        let mut declarations = self.resource_declarations();
        declarations.declare(ResourceBound::PassTimeBudget, BoundRole::Attestation);
        let owner = ResourceRunOwner::builder()
            .bounds(bounds)
            .declarations(&declarations)
            .build();
        let context = PassContext::builder()
            .resources(owner.resources())
            .deadline(Deadline::starting_now(bounds.pass_time_budget()))
            .build();
        context.checkpoint()?;
        let image = self.load_in_context(input, &context)?;
        context.checkpoint()?;
        owner.validate_publication()?;
        Ok(image)
    }

    /// Loads under the caller's existing deadline and resource bounds.
    ///
    /// Checks every allocation and parsing step through the caller's checked resource capability.
    ///
    /// # Errors
    ///
    /// A spent deadline or the provider's typed loading refusal.
    fn load_in_context(
        &self,
        input: &[u8],
        context: &PassContext,
    ) -> Result<LoadedImage, LoadError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::loading_context;
    use precision_pass_host::PassStop;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Debug, Default)]
    struct RefusingLoader(AtomicUsize);

    impl Loader for RefusingLoader {
        fn resource_declarations(&self) -> BoundDeclarations {
            [(ResourceBound::InputSize, BoundRole::Attestation)]
                .into_iter()
                .collect()
        }

        fn load_in_context(
            &self,
            input: &[u8],
            context: &PassContext,
        ) -> Result<LoadedImage, LoadError> {
            context.checkpoint()?;
            self.0.fetch_add(1, Ordering::SeqCst);
            context
                .resources()
                .check(ResourceBound::InputSize, input.len() as u64)?;
            Err(LoadError::Unsupported64Bit)
        }
    }

    #[test]
    fn checked_loading_keeps_caller_bounds_and_refuses_expired_work_before_parsing() {
        let loader = RefusingLoader::default();
        let bounds = ResourceBounds::builder().input_size_bytes(0).build();
        let context = loading_context(bounds);
        assert!(matches!(
            loader.load_in_context(b"x", &context),
            Err(LoadError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::InputSize,
                limit: 0,
                attempted: 1
            }))
        ));
        assert_eq!(loader.0.load(Ordering::SeqCst), 1);
        let bounds = ResourceBounds::builder().pass_time_budget_ms(0).build();
        let context = loading_context(bounds);
        assert!(matches!(
            loader.load_in_context(b"x", &context),
            Err(LoadError::Context(PassStop::DeadlineReached))
        ));
        assert_eq!(loader.0.load(Ordering::SeqCst), 1);
    }
}
