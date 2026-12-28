use super::StorageError;
use super::register_slice_fields::RegisterSliceFields;
use precision_binary_model::{BitCount, X86Register};
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

/// Nonempty bit slice within one architectural register.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "RegisterSliceFields", deny_unknown_fields)]
pub struct RegisterSlice {
    fields: RegisterSliceFields,
}

impl std::fmt::Debug for RegisterSlice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RegisterSlice")
            .field("register", &self.fields.register)
            .field("offset", &self.fields.offset)
            .field("size", &self.fields.size)
            .finish()
    }
}

impl Serialize for RegisterSlice {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.fields.serialize(serializer)
    }
}

impl WireValue for RegisterSlice {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.fields, visitor)
    }
}

#[bon::bon]
impl RegisterSlice {
    /// Checked register slice, numbered from the least-significant bit.
    ///
    /// # Errors
    ///
    /// [`StorageError`] for empty, overflowing or out-of-register slices.
    #[builder(finish_fn = build)]
    pub fn new(
        register: X86Register,
        offset: BitCount,
        size: BitCount,
    ) -> Result<Self, StorageError> {
        if size.get() == 0 {
            return Err(StorageError::ZeroRegisterSize);
        }
        let end = offset
            .get()
            .checked_add(size.get())
            .ok_or(StorageError::RegisterRangeOverflow { offset, size })?;
        if end > register.width().get() {
            return Err(StorageError::OutsideRegister {
                register,
                offset,
                size,
            });
        }
        Ok(Self {
            fields: RegisterSliceFields {
                register,
                offset,
                size,
            },
        })
    }
}
impl RegisterSlice {
    /// Architectural register identity.
    #[must_use]
    pub const fn register(self) -> X86Register {
        self.fields.register
    }
    /// First register bit, from the least-significant end.
    #[must_use]
    pub const fn offset(self) -> BitCount {
        self.fields.offset
    }
    /// Slice width.
    #[must_use]
    pub const fn size(self) -> BitCount {
        self.fields.size
    }
    pub(super) const fn prefix(self, size: BitCount) -> Self {
        Self {
            fields: RegisterSliceFields {
                size,
                ..self.fields
            },
        }
    }

    pub(super) fn joined(self, next: Self) -> Option<Self> {
        if self.register() != next.register()
            || self.offset().get() + self.size().get() != next.offset().get()
        {
            return None;
        }
        Some(Self {
            fields: RegisterSliceFields {
                size: BitCount::new(self.size().get() + next.size().get()),
                ..self.fields
            },
        })
    }
}
impl TryFrom<RegisterSliceFields> for RegisterSlice {
    type Error = StorageError;
    fn try_from(fields: RegisterSliceFields) -> Result<Self, Self::Error> {
        Self::builder()
            .register(fields.register)
            .offset(fields.offset)
            .size(fields.size)
            .build()
    }
}

/// Refusal of a register slice source: its fields, or the validated bit range.
#[derive(Debug, thiserror::Error)]
pub enum RegisterSliceSourceError {
    /// The register slice fields are not a valid declaration.
    #[error("register slice source fields are invalid")]
    Fields(#[source] <RegisterSliceFields as precision_wire_model::SourceModel>::Error),
    /// The fields name a bit range outside the register.
    #[error("register slice source range is invalid")]
    Storage(#[from] StorageError),
}

impl precision_wire_model::SourceConstruction for RegisterSlice {
    type Value = Self;

    fn construct_direct(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, RegisterSliceSourceError>,
        source: precision_wire_model::SourceNode<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, RegisterSliceSourceError> {
        let std::ops::ControlFlow::Continue(fields) =
            operation.with_child(RegisterSliceSourceError::Fields, |child| {
                <RegisterSliceFields as precision_wire_model::SourceConstruction>::construct_direct(
                    child, source,
                )
            })?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        match Self::try_from(fields) {
            Ok(value) => Ok(std::ops::ControlFlow::Continue(value)),
            Err(source) => operation
                .fail(source.into())
                .map(|_| std::ops::ControlFlow::Break(())),
        }
    }
}

impl precision_wire_model::SourceModel for RegisterSlice {
    type Error = RegisterSliceSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        match source {
            RegisterSliceSourceError::Fields(source) => {
                <RegisterSliceFields as precision_wire_model::SourceModel>::classify_source_failure(
                    source,
                )
            }
            RegisterSliceSourceError::Storage(_) => {
                precision_wire_model::SourceFailureClass::SemanticRejection
            }
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        match source {
            RegisterSliceSourceError::Fields(source) => <RegisterSliceFields as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(source, visitor),
            RegisterSliceSourceError::Storage(_) => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    fn with_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::SourceNode<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        let std::ops::ControlFlow::Continue(value) =
            <Self as precision_wire_model::SourceConstruction>::construct_direct(
                operation, source,
            )?
        else {
            return Ok(precision_wire_model::Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

impl precision_wire_model::BufferedSourceConstruction for RegisterSlice {
    type Value = Self;

    fn construct_buffered(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, RegisterSliceSourceError>,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, RegisterSliceSourceError> {
        <Self as precision_wire_model::SourceConstruction>::construct_direct(
            operation,
            source.node(),
        )
    }
}

impl precision_wire_model::BufferedSourceModel for RegisterSlice {
    type Error = RegisterSliceSourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <Self as precision_wire_model::SourceModel>::classify_source_failure(source)
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        <Self as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            source, visitor,
        )
    }

    fn with_buffered_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        let std::ops::ControlFlow::Continue(value) =
            <Self as precision_wire_model::BufferedSourceConstruction>::construct_buffered(
                operation, source,
            )?
        else {
            return Ok(precision_wire_model::Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_binary_model::X86Register32;

    #[test]
    fn register_slice_inspection_preserves_field_shape_failure() {
        use precision_wire_model::{
            ObjectModelError, SourceFailureClass, SourceModel, SourceShape, SourceShapeError,
        };

        let source =
            RegisterSliceSourceError::Fields(ObjectModelError::Shape(SourceShapeError::Mismatch {
                expected: SourceShape::Object,
                found: SourceShape::Null,
            }));
        assert_eq!(
            RegisterSlice::classify_source_failure(&source),
            SourceFailureClass::SemanticRejection
        );
    }
    #[test]
    fn slices_check_width_empty_ranges_overflow_and_serde() {
        let register = X86Register::General {
            register: X86Register32::Eax,
        };
        let slice = |offset, size| {
            RegisterSlice::builder()
                .register(register)
                .offset(BitCount::new(offset))
                .size(BitCount::new(size))
                .build()
        };
        let high_byte = slice(8, 8).unwrap();
        assert_eq!(
            (high_byte.register(), high_byte.offset(), high_byte.size()),
            (register, BitCount::new(8), BitCount::new(8))
        );
        assert_eq!(slice(0, 0), Err(StorageError::ZeroRegisterSize));
        assert!(matches!(
            slice(31, 2),
            Err(StorageError::OutsideRegister { .. })
        ));
        assert!(matches!(
            slice(u64::MAX, 1),
            Err(StorageError::RegisterRangeOverflow { .. })
        ));
        let json = serde_json::to_string(&high_byte).unwrap();
        assert_eq!(
            serde_json::from_str::<RegisterSlice>(&json).unwrap(),
            high_byte
        );
        assert!(serde_json::from_str::<RegisterSlice>(&json.replace("\"8\"", "\"80\"")).is_err());
        assert!(
            serde_json::from_str::<RegisterSlice>(&json.replace('}', ",\"extra\":1}")).is_err()
        );
    }
}
