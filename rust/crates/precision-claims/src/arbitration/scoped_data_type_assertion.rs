use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_types::{CheckedIntegerError, FieldNameKind, ScopedIntegerValue};

use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_data_type_value::ScopedDataTypeValue;
use super::scoped_text::ScopedText;
use crate::DataTypeAssertion;
use crate::value::DataTypeAssertionBorrowed;

/// Data assertion and its original variable-payload reservations.
pub(super) struct ScopedDataTypeAssertion<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    value: ScopedDataTypeValue<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedDataTypeAssertion<'_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("ScopedDataTypeAssertion")
            .field(&self.borrowed())
            .finish()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedDataTypeAssertion<'_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.borrowed(), visitor)
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedDataTypeAssertion<'memory, 'resources, A>
{
    /// Copies an assertion under its original memory account and checkpoint.
    #[cfg(test)]
    pub(super) fn copy<E>(
        source: &DataTypeAssertion,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        Self::copy_borrowed(source.into(), memory, checkpoint)
    }

    /// Copies borrowed assertion fields without detaching their source owners.
    pub(super) fn copy_borrowed<E>(
        source: DataTypeAssertionBorrowed<'_>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let child_frame = match source {
            DataTypeAssertionBorrowed::ObservedInteger { .. }
            | DataTypeAssertionBorrowed::FieldObservedInteger { .. } => {
                size_of::<ScopedIntegerValue<MemoryReservation<'memory, 'resources, A>>>()
            }
            DataTypeAssertionBorrowed::FieldName { .. } => {
                size_of::<ScopedText<'memory, 'resources, A, FieldNameKind>>()
            }
            _ => 0,
        };
        let frame = memory
            .reserve((size_of::<Self>() - child_frame) as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let value = match source {
            DataTypeAssertionBorrowed::ObservedInteger { value } => ScopedDataTypeValue::Integer {
                index: None,
                value: copy_integer(value, memory, checkpoint)?,
            },
            DataTypeAssertionBorrowed::FieldObservedInteger { index, value } => {
                ScopedDataTypeValue::Integer {
                    index: Some(index),
                    value: copy_integer(value, memory, checkpoint)?,
                }
            }
            DataTypeAssertionBorrowed::FieldName { index, name } => ScopedDataTypeValue::Name {
                index,
                value: ScopedText::copy(name, memory, checkpoint)?,
            },
            DataTypeAssertionBorrowed::Type { type_id } => {
                ScopedDataTypeValue::Fixed(DataTypeAssertion::Type { type_id })
            }
            DataTypeAssertionBorrowed::Shape { shape } => {
                ScopedDataTypeValue::Fixed(DataTypeAssertion::Shape { shape })
            }
            DataTypeAssertionBorrowed::Size { bits } => {
                ScopedDataTypeValue::Fixed(DataTypeAssertion::Size { bits })
            }
            DataTypeAssertionBorrowed::MinimumSize { bits } => {
                ScopedDataTypeValue::Fixed(DataTypeAssertion::MinimumSize { bits })
            }
            DataTypeAssertionBorrowed::FieldPresence { index, presence } => {
                ScopedDataTypeValue::Fixed(DataTypeAssertion::FieldPresence { index, presence })
            }
            DataTypeAssertionBorrowed::FieldType { index, type_id } => {
                ScopedDataTypeValue::Fixed(DataTypeAssertion::FieldType { index, type_id })
            }
            DataTypeAssertionBorrowed::FieldOffset { index, bits } => {
                ScopedDataTypeValue::Fixed(DataTypeAssertion::FieldOffset { index, bits })
            }
            DataTypeAssertionBorrowed::FieldSize { index, bits } => {
                ScopedDataTypeValue::Fixed(DataTypeAssertion::FieldSize { index, bits })
            }
            DataTypeAssertionBorrowed::FieldMinimumSize { index, bits } => {
                ScopedDataTypeValue::Fixed(DataTypeAssertion::FieldMinimumSize { index, bits })
            }
            DataTypeAssertionBorrowed::Prototype { assertion } => {
                ScopedDataTypeValue::Fixed(DataTypeAssertion::Prototype { assertion })
            }
        };
        Ok(Self {
            value,
            _frame: frame,
        })
    }

    /// Borrows semantic fields without detaching any retained payload.
    pub(super) fn borrowed(&self) -> DataTypeAssertionBorrowed<'_> {
        match &self.value {
            ScopedDataTypeValue::Fixed(value) => value.into(),
            ScopedDataTypeValue::Integer { index: None, value } => {
                DataTypeAssertionBorrowed::ObservedInteger {
                    value: value.value(),
                }
            }
            ScopedDataTypeValue::Integer {
                index: Some(index),
                value,
            } => DataTypeAssertionBorrowed::FieldObservedInteger {
                index: *index,
                value: value.value(),
            },
            ScopedDataTypeValue::Name { index, value } => DataTypeAssertionBorrowed::FieldName {
                index: *index,
                name: value.text(),
            },
        }
    }
}

fn copy_integer<'memory, 'resources, A, E>(
    source: &precision_types::IntegerValue,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    ScopedIntegerValue<MemoryReservation<'memory, 'resources, A>>,
    ResolutionAdmissionError<E>,
>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    source
        .copy_checked(
            &mut |count, size| {
                let bytes = memory
                    .checked_product(count as u64, size as u64)
                    .map_err(E::from)
                    .map_err(ResolutionAdmissionError::Stopped)?;
                memory
                    .reserve(bytes)
                    .map_err(E::from)
                    .map_err(ResolutionAdmissionError::Stopped)
            },
            &mut || checkpoint().map_err(ResolutionAdmissionError::Stopped),
        )
        .map_err(|error| match error {
            CheckedIntegerError::Stopped(source) => source,
            CheckedIntegerError::Allocation(source) => ResolutionAdmissionError::Allocation(source),
            CheckedIntegerError::Invalid(source) => {
                ResolutionAdmissionError::IntegerEncoding(source)
            }
        })
}

#[cfg(test)]
mod tests {
    mod wire_test_support {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/wire_support/mod.rs"
        ));
    }

    use precision_binary_model::{BitCount, ElementCount};
    use precision_resource_bounds::{
        ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory,
    };
    use precision_types::{
        FieldIndex, FieldName, FieldPresence, IntegerValue, PrimitiveEncoding, TypeId, TypeShape,
    };

    use super::{DataTypeAssertion, ResolutionAdmissionError, ScopedDataTypeAssertion};
    use crate::PrototypeAssertion;

    #[derive(Debug, thiserror::Error)]
    enum Stop {
        #[error("resource refusal")]
        Resource(#[from] ResourceBoundError),
        #[error("checkpoint stopped")]
        Checkpoint,
    }

    #[test]
    fn retained_assertions_preserve_wire_values_and_original_stops() {
        let index = FieldIndex::new(0);
        let type_id = TypeId::from_digest([1; 32]);
        let integer = IntegerValue::from_signed_bytes_be(&[1; 32]);
        let assertions = [
            DataTypeAssertion::Type { type_id },
            DataTypeAssertion::ObservedInteger {
                value: integer.clone(),
            },
            DataTypeAssertion::FieldObservedInteger {
                index,
                value: integer,
            },
            DataTypeAssertion::Shape {
                shape: TypeShape::Primitive {
                    encoding: PrimitiveEncoding::SignedInteger,
                },
            },
            DataTypeAssertion::Size {
                bits: BitCount::new(8),
            },
            DataTypeAssertion::MinimumSize {
                bits: BitCount::new(8),
            },
            DataTypeAssertion::FieldPresence {
                index,
                presence: FieldPresence::Present,
            },
            DataTypeAssertion::FieldName {
                index,
                name: FieldName::new("champ").unwrap(),
            },
            DataTypeAssertion::FieldType { index, type_id },
            DataTypeAssertion::FieldOffset {
                index,
                bits: BitCount::new(8),
            },
            DataTypeAssertion::FieldSize {
                index,
                bits: BitCount::new(8),
            },
            DataTypeAssertion::FieldMinimumSize {
                index,
                bits: BitCount::new(8),
            },
            DataTypeAssertion::Prototype {
                assertion: PrototypeAssertion::ParameterCount {
                    count: ElementCount::new(1),
                },
            },
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        for source in &assertions {
            let mut checks = 0;
            let copy = ScopedDataTypeAssertion::copy(source, &memory, &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
            wire_test_support::assert_root(&copy, &serde_json::to_value(source).unwrap());
            assert_eq!(
                copy.borrowed()
                    .compare_checked(source.into(), &mut || Ok::<_, Stop>(()))
                    .unwrap(),
                std::cmp::Ordering::Equal
            );
            drop(copy);
            assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
            for stop_at in 1..=checks {
                let mut reached = 0;
                let stopped = ScopedDataTypeAssertion::copy(source, &memory, &mut || {
                    reached += 1;
                    if reached == stop_at {
                        Err(Stop::Checkpoint)
                    } else {
                        Ok(())
                    }
                });
                assert!(matches!(
                    stopped,
                    Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
                ));
                assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
            }
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn variable_payloads_refuse_one_below_and_progress_at_the_exact_bound() {
        let name = FieldName::new("résultat").unwrap();
        let integer_bytes = [1; 32];
        let cases = [
            (
                DataTypeAssertion::FieldName {
                    index: FieldIndex::new(0),
                    name: name.clone(),
                },
                name.as_str().len(),
            ),
            (
                DataTypeAssertion::ObservedInteger {
                    value: IntegerValue::from_signed_bytes_be(&integer_bytes),
                },
                integer_bytes.len(),
            ),
        ];
        let sibling_bytes = size_of::<u64>() as u64;
        for (source, payload_bytes) in cases {
            let exact = sibling_bytes
                + size_of::<ScopedDataTypeAssertion<'_, '_, ResourceBounds>>() as u64
                + payload_bytes as u64;
            for limit in [exact - 1, exact] {
                let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
                let memory = ScopedMemory::new(&bounds);
                let sibling = memory.reserve(sibling_bytes).unwrap();
                let copied =
                    ScopedDataTypeAssertion::copy(&source, &memory, &mut || Ok::<_, Stop>(()));
                if limit < exact {
                    assert!(
                        matches!(copied, Err(ResolutionAdmissionError::Stopped(Stop::Resource(
                        ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
                    ))) if actual == limit && attempted == exact)
                    );
                } else {
                    let copied = copied.unwrap();
                    wire_test_support::assert_root(
                        &copied,
                        &serde_json::to_value(&source).unwrap(),
                    );
                    drop(copied);
                }
                assert_eq!(memory.retained_bytes(), sibling_bytes);
                drop(sibling);
            }
        }
    }
}
