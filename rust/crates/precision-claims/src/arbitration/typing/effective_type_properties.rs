use precision_resource_bounds::ResourceAdmission;

use super::super::resolution_admission_error::ResolutionAdmissionError;
use super::super::scalar_value::ScalarValue;
use super::effective_type_property::EffectiveTypeProperty;
use super::{ScopedConstrainedWidths, ScopedOriginalTypeDefinition, ScopedOriginalTypeDefinitions};

/// Visits resolved shape and constrained-width supports in original fact order.
pub(in crate::arbitration) fn visit<A, E>(
    original: &ScopedOriginalTypeDefinitions<'_, '_, '_, A>,
    widths: &ScopedConstrainedWidths<'_, '_, '_, A>,
    visitor: &mut impl FnMut(
        EffectiveTypeProperty<'_>,
        &mut dyn FnMut() -> Result<(), E>,
    ) -> Result<(), ResolutionAdmissionError<E>>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<(), ResolutionAdmissionError<E>>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
    let _frame = original
        .memory()
        .reserve(size_of::<EffectiveTypeProperty<'_>>() as u64)
        .map_err(E::from)
        .map_err(ResolutionAdmissionError::Stopped)?;
    let mut width_index = 0;
    for property in original.properties() {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        match property {
            ScopedOriginalTypeDefinition::Shape { fact, value } => {
                let type_id = fact
                    .element()
                    .type_id()
                    .ok_or(ResolutionAdmissionError::TypePropertyIdentity { fact: *fact })?;
                if let ScalarValue::Resolved { support } = value.scalar().value() {
                    visitor(
                        EffectiveTypeProperty::Shape {
                            type_id,
                            fact: *fact,
                            support,
                        },
                        checkpoint,
                    )?;
                }
            }
            ScopedOriginalTypeDefinition::Size { fact, .. } => {
                let type_id = fact
                    .element()
                    .type_id()
                    .ok_or(ResolutionAdmissionError::TypePropertyIdentity { fact: *fact })?;
                let Some((found, value)) = widths.widths().get(width_index) else {
                    return Err(ResolutionAdmissionError::TypeWidthMismatch {
                        expected: Some(type_id),
                        found: None,
                    });
                };
                if *found != *fact {
                    return Err(ResolutionAdmissionError::TypeWidthMismatch {
                        expected: Some(type_id),
                        found: found.element().type_id(),
                    });
                }
                width_index += 1;
                if let ScalarValue::Resolved { support } = value.scalar().value() {
                    visitor(
                        EffectiveTypeProperty::Size {
                            type_id,
                            fact: *fact,
                            support,
                        },
                        checkpoint,
                    )?;
                }
            }
        }
    }
    if let Some((fact, _)) = widths.widths().get(width_index) {
        return Err(ResolutionAdmissionError::TypeWidthMismatch {
            expected: None,
            found: fact.element().type_id(),
        });
    }
    Ok(())
}
