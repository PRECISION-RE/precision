use super::DerivedRecipe;

/// Server-registered authority for one reproducible recipe.
#[derive(Debug)]
pub struct ProducerCapability {
    pub(crate) recipe: DerivedRecipe,
}
