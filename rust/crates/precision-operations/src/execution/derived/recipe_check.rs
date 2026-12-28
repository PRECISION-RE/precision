use crate::{NativeProducerError, OperationError};
use precision_claims::SelectedAnalysis;
use precision_journal::{DerivedRecipe, JournalError};

/// Refuses a running recipe that cannot reproduce the selection it is asked to recompute.
///
/// The producer name, then the producer identity, then the namespace and the request are compared, and the first
/// difference is the refusal.
///
/// # Errors
///
/// [`NativeProducerError::UnavailableProducer`] when the producer name differs,
/// [`NativeProducerError::ProducerChanged`] when only the producer identity differs,
/// [`NativeProducerError::RecipeChanged`] when the namespace or the request differs.
pub(super) fn check_selected_recipe(
    selection: &SelectedAnalysis,
    recipe: &DerivedRecipe,
) -> Result<(), OperationError> {
    if recipe.request.producer.name() != selection.request.producer.name() {
        return Err(NativeProducerError::UnavailableProducer {
            producer: selection.request.producer.clone(),
        }
        .into());
    }
    if recipe.request.producer != selection.request.producer {
        return Err(NativeProducerError::ProducerChanged {
            expected: selection.request.producer.clone(),
            actual: recipe.request.producer.clone(),
        }
        .into());
    }
    let actual = recipe.namespace().map_err(JournalError::from)?;
    if actual != selection.namespace || recipe.request != selection.request {
        return Err(NativeProducerError::RecipeChanged {
            expected: selection.namespace,
            actual,
        }
        .into());
    }
    Ok(())
}
