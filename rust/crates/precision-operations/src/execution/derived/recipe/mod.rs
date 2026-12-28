mod admission_pass;

use super::super::Operations;
use crate::{NativeProducerError, OperationError};
use admission_pass::RecipeAdmissionPass;
use precision_binary_model::{InputIdentity, VirtualAddress};
use precision_journal::{DerivedRecipe, JournalError};
use precision_pass_host::{Pass, PassContext, PassIdentity, PassTrigger};
use precision_store::Store;
use precision_version_control::VersionControl;
use std::ops::ControlFlow;

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Complete native recipe from actual loaded bytes and server-owned used providers.
    ///
    /// # Errors
    /// Actual resource, loading, provider attestation, mapping or exact identity refusal.
    pub fn native_recipe(
        &self,
        input: InputIdentity,
        additional_entries: &[VirtualAddress],
        minimum_string_characters: u32,
    ) -> Result<ControlFlow<(), DerivedRecipe>, OperationError> {
        let (owner, context) = self.retention_scope();
        let ControlFlow::Continue(recipe) = self.native_recipe_in_context(
            input,
            additional_entries,
            minimum_string_characters,
            &context,
            PassTrigger::Requested,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        owner.validate_publication()?;
        Ok(ControlFlow::Continue(recipe))
    }

    pub(super) fn native_recipe_in_context(
        &self,
        input: InputIdentity,
        additional_entries: &[VirtualAddress],
        minimum_string_characters: u32,
        context: &PassContext,
        trigger: PassTrigger,
    ) -> Result<ControlFlow<(), DerivedRecipe>, OperationError> {
        let pass = RecipeAdmissionPass::builder()
            .identity(PassIdentity::built_in(
                crate::constants::NATIVE_RECIPE_PASS_NAME,
            )?)
            .additional_entries(additional_entries)
            .build();
        let prepared = self
            .host
            .run_with_context(&pass, trigger, context, |context| {
                let ControlFlow::Continue(entries) = pass.run(context)? else {
                    return Ok(ControlFlow::Break(()));
                };
                let recipe =
                    match self.build_native_recipe(input, entries, minimum_string_characters) {
                        Ok(flow) => flow.map_continue(Ok),
                        Err(source) => ControlFlow::Continue(Err(source)),
                    };
                Ok(recipe)
            })?;
        match prepared {
            ControlFlow::Continue(report) => report.into_output().map(ControlFlow::Continue),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }

    /// Reconstructs and compares the complete recipe under the caller's checked context.
    pub(super) fn validate_native_recipe(
        &self,
        recipe: &DerivedRecipe,
        context: Option<&PassContext>,
    ) -> Result<ControlFlow<()>, OperationError> {
        let actual = if let Some(context) = context {
            self.native_recipe_in_context(
                recipe.request.input,
                &recipe.request.additional_entries,
                recipe.request.minimum_string_characters,
                context,
                PassTrigger::Requested,
            )?
        } else {
            self.native_recipe(
                recipe.request.input,
                &recipe.request.additional_entries,
                recipe.request.minimum_string_characters,
            )?
        };
        let ControlFlow::Continue(actual) = actual else {
            return Ok(ControlFlow::Break(()));
        };
        if &actual != recipe {
            return Err(NativeProducerError::RecipeChanged {
                expected: recipe.namespace().map_err(JournalError::from)?,
                actual: actual.namespace().map_err(JournalError::from)?,
            }
            .into());
        }
        Ok(ControlFlow::Continue(()))
    }

    fn build_native_recipe(
        &self,
        input: InputIdentity,
        additional_entries: Vec<VirtualAddress>,
        minimum_string_characters: u32,
    ) -> Result<ControlFlow<(), DerivedRecipe>, OperationError> {
        let ControlFlow::Continue(loaded) = self.image(input)? else {
            return Ok(ControlFlow::Break(()));
        };
        let declarations = crate::native::producer_declarations(
            loaded.load_declarations(),
            self.parts.msvc_metadata(),
        );
        let owner = precision_resource_bounds::ResourceRunOwner::builder()
            .bounds(&self.bounds)
            .declarations(&declarations)
            .build();
        let identity_bounds = owner.resources().identity_bounds();
        let hosted = loaded
            .hosted()
            .ok_or(NativeProducerError::UnacceptedInput)?;
        let recipe = self
            .native_providers()
            .recipe(
                hosted,
                additional_entries,
                minimum_string_characters,
                identity_bounds,
            )
            .map_err(NativeProducerError::from)?;
        Ok(ControlFlow::Continue(recipe))
    }
}
