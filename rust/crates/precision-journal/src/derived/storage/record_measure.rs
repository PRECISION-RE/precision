use precision_project_format::{CountSink, EmissionError, EmissionMode, emit_scoped};
use precision_wire_model::WireValue;

/// Canonical record length while the original account retains the complete emission frame.
pub(crate) fn record_length_in<V: WireValue + ?Sized>(
    value: &V,
    memory: &precision_resource_bounds::ScopedMemory<
        '_,
        impl precision_resource_bounds::ResourceAdmission<Error: Into<crate::DerivedError>> + ?Sized,
    >,
) -> Result<u64, crate::DerivedError> {
    let _frame = memory
        .reserve((super::emission::EMISSION_FRAME_BYTES + size_of::<CountSink>()) as u64)
        .map_err(Into::<crate::DerivedError>::into)?;
    record_length(value).map_err(crate::DerivedError::RecordEmission)
}

/// Canonical record length without retaining encoded bytes.
///
/// # Errors
/// Original scoped projection, numeric or counting failure.
pub(crate) fn record_length<V: WireValue + ?Sized>(value: &V) -> Result<u64, EmissionError> {
    let mut count = CountSink::default();
    emit_scoped(value, EmissionMode::Record, &mut count)?;
    Ok(count.count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_counting_retains_the_original_emission_frame_and_sibling() {
        use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};
        let frame = (super::super::emission::EMISSION_FRAME_BYTES + size_of::<CountSink>()) as u64;
        let required = 32 + frame;
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(required - 1)
            .build();
        let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        assert!(
            matches!(record_length_in(&"state", &memory), Err(crate::DerivedError::Bound(ResourceBoundError::LimitReached {
            bound: ResourceBound::PassMemory, limit, attempted,
        })) if limit == required - 1 && attempted == required)
        );
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        let bounds = ResourceBounds::default();
        let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        assert_eq!(record_length_in(&"state", &memory).unwrap(), 7);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn record_lengths_match_complete_owned_header_and_state_encodings() {
        let header = crate::derived::tests::support::stored_header();
        assert_eq!(
            record_length(&header).unwrap(),
            precision_project_format::encode_record(&header)
                .unwrap()
                .len() as u64
        );
        assert_eq!(
            record_length(&header.state).unwrap(),
            precision_project_format::encode_record(&header.state)
                .unwrap()
                .len() as u64
        );
    }

    #[test]
    fn record_measurement_preserves_the_actual_numeric_refusal() {
        assert!(matches!(
            record_length(&u64::MAX),
            Err(EmissionError::UnsafeInteger {
                negative: false,
                magnitude: u64::MAX,
            })
        ));
        let bounds = precision_resource_bounds::ResourceBounds::default();
        let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
        assert!(matches!(
            record_length_in(&u64::MAX, &memory),
            Err(crate::DerivedError::RecordEmission(
                EmissionError::UnsafeInteger {
                    negative: false,
                    magnitude: u64::MAX,
                }
            ))
        ));
        assert_eq!(memory.retained_bytes(), 0);
    }
}
