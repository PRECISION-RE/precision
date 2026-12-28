use precision_binary_model::{InputIdentityHasher, StageMapping};
use precision_function_bodies::{FunctionBodyContent, FunctionBodyContentInput};
use precision_pass_host::PassBudget;
use precision_reproducibility::ProviderReproducibility;
use precision_resource_bounds::ResourceBound;

use super::{
    LoadedBodyContentError, LoadedBodyContentInput, backing, constants::INPUT_IDENTITY_CHUNK_BYTES,
};
use crate::LoadedInput;

/// Complete body bytes bound to their actual retained input, mapping and captured load origin.
#[derive(Debug, bon::Builder)]
#[builder(builder_type(vis = "pub(crate)"))]
pub struct LoadedBodyContent<'loaded, 'body> {
    loaded: &'loaded LoadedInput,
    content: FunctionBodyContent<'body, 'loaded>,
}

impl<'loaded, 'body> LoadedBodyContent<'loaded, 'body> {
    /// Verify the original input and retain every requested file or mapped runtime byte.
    ///
    /// # Errors
    /// Input mismatch, invalid entry, absent/truncated backing or original pass refusal.
    pub fn parse(
        input: &LoadedBodyContentInput<'loaded, 'body>,
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, LoadedBodyContentError> {
        budget.checkpoint()?;
        input.body.validate_entry(input.entry)?;
        budget
            .context()
            .check_bound(ResourceBound::InputSize, input.loaded.bytes().len() as u64)?;
        budget.charge_storage::<InputIdentityHasher>(0)?;
        let mut hash = InputIdentityHasher::new();
        for bytes in input.loaded.bytes().chunks(INPUT_IDENTITY_CHUNK_BYTES) {
            budget.checkpoint()?;
            hash.update(bytes);
        }
        budget.checkpoint()?;
        let found = hash.finish();
        let expected = input.loaded.image().identity();
        if found != expected {
            return Err(LoadedBodyContentError::InputIdentity { expected, found });
        }
        let backing = backing::complete(input, budget)?;
        let content_input = FunctionBodyContentInput::builder()
            .body(input.body)
            .entry(input.entry)
            .machine(input.loaded.image().machine())
            .mode(input.mode)
            .backing(&backing)
            .build();
        let content = FunctionBodyContent::parse(&content_input, budget)?;
        budget.charge::<Self>(0)?;
        Ok(Self::builder()
            .loaded(input.loaded)
            .content(content)
            .build())
    }

    /// Actual immutable input owner whose full byte identity was verified.
    pub const fn loaded(&self) -> &'loaded LoadedInput {
        self.loaded
    }

    /// Complete content in the requested stage, without semantic extent promotion.
    pub const fn content(&self) -> &FunctionBodyContent<'body, 'loaded> {
        &self.content
    }

    /// Exact file/runtime correspondence retained by the actual loaded image.
    pub const fn mapping(&self) -> &'loaded StageMapping {
        self.loaded.image().mapping()
    }

    /// Actual captured loader origin, preserving uncached or attested eligibility.
    pub const fn load_origin(&self) -> &'loaded ProviderReproducibility {
        self.loaded.load_origin()
    }
}
