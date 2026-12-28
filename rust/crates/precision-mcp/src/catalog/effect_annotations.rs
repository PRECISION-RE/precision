use precision_contract_projection::{EffectClass, Idempotency};
use precision_registry::RegisteredOperation;
use rmcp::model::ToolAnnotations;

/// The effects of a tool on the project and its persistent cache.
/// A query that only reads existing results is read-only. An analysis that can publish a report is not.
#[derive(Debug, Clone, Copy)]
pub struct EffectAnnotations;

impl EffectAnnotations {
    /// The annotations of the tool that calls `operation`.
    #[must_use]
    pub fn of(operation: &RegisteredOperation) -> ToolAnnotations {
        let idempotency = operation.idempotency();
        let read_only = operation.is_read_only();
        let annotations = ToolAnnotations::new()
            .open_world(false)
            .read_only(read_only);
        if read_only {
            return annotations;
        }
        annotations
            .destructive(Self::destructive(operation.effect()))
            .idempotent(matches!(
                idempotency,
                Idempotency::Idempotent | Idempotency::NoSideEffects
            ))
    }

    /// Whether the effect removes or replaces what was there; an addition is not destructive.
    const fn destructive(effect: EffectClass) -> bool {
        match effect {
            EffectClass::Revert | EffectClass::Discard => true,
            EffectClass::Unspecified
            | EffectClass::Read
            | EffectClass::Write
            | EffectClass::Version
            | EffectClass::Control => false,
        }
    }
}
