use super::StorageError;
use super::stack_location_fields::StackLocationFields;
use precision_binary_model::{BitCount, ByteDisplacement};
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

/// Nonempty stack bit range relative to the stack pointer at function entry.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "StackLocationFields", deny_unknown_fields)]
pub struct StackLocation {
    fields: StackLocationFields,
}

impl std::fmt::Debug for StackLocation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StackLocation")
            .field("offset", &self.fields.offset)
            .field("size", &self.fields.size)
            .finish()
    }
}

impl Serialize for StackLocation {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.fields.serialize(serializer)
    }
}

impl WireValue for StackLocation {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.fields, visitor)
    }
}

#[bon::bon]
impl StackLocation {
    /// Stack storage anchored to the entry stack pointer.
    ///
    /// # Errors
    ///
    /// [`StorageError::ZeroStackSize`] for an empty location.
    #[builder(finish_fn = build)]
    pub fn new(offset: ByteDisplacement, size: BitCount) -> Result<Self, StorageError> {
        if size.get() == 0 {
            return Err(StorageError::ZeroStackSize);
        }
        Ok(Self {
            fields: StackLocationFields { offset, size },
        })
    }
}
impl StackLocation {
    /// Signed byte displacement from the entry stack pointer.
    #[must_use]
    pub const fn offset(self) -> ByteDisplacement {
        self.fields.offset
    }
    /// Size of the stack range in bits.
    #[must_use]
    pub const fn size(self) -> BitCount {
        self.fields.size
    }
    pub(super) const fn prefix(self, size: BitCount) -> Self {
        Self {
            fields: StackLocationFields {
                size,
                ..self.fields
            },
        }
    }

    pub(super) fn joined(self, next: Self) -> Option<Self> {
        let end = i128::from(self.offset().get()) * super::constants::BITS_PER_BYTE
            + i128::from(self.size().get());
        if end != i128::from(next.offset().get()) * super::constants::BITS_PER_BYTE {
            return None;
        }
        Some(Self {
            fields: StackLocationFields {
                size: BitCount::new(self.size().get().checked_add(next.size().get())?),
                ..self.fields
            },
        })
    }
}
impl TryFrom<StackLocationFields> for StackLocation {
    type Error = StorageError;
    fn try_from(fields: StackLocationFields) -> Result<Self, Self::Error> {
        Self::builder()
            .offset(fields.offset)
            .size(fields.size)
            .build()
    }
}

/// Refusal of a stack location source: its fields, or the validated bit range.
#[derive(Debug, thiserror::Error)]
pub enum StackLocationSourceError {
    /// The stack location fields are not a valid declaration.
    #[error("stack location source fields are invalid")]
    Fields(#[source] <StackLocationFields as precision_wire_model::SourceModel>::Error),
    /// The fields name a bit range outside the register.
    #[error("stack location source range is invalid")]
    Storage(#[from] StorageError),
}

impl precision_wire_model::SourceConstruction for StackLocation {
    type Value = Self;

    fn construct_direct(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, StackLocationSourceError>,
        source: precision_wire_model::SourceNode<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, StackLocationSourceError> {
        let std::ops::ControlFlow::Continue(fields) =
            operation.with_child(StackLocationSourceError::Fields, |child| {
                <StackLocationFields as precision_wire_model::SourceConstruction>::construct_direct(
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

impl precision_wire_model::SourceModel for StackLocation {
    type Error = StackLocationSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        match source {
            StackLocationSourceError::Fields(source) => {
                <StackLocationFields as precision_wire_model::SourceModel>::classify_source_failure(
                    source,
                )
            }
            StackLocationSourceError::Storage(_) => {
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
            StackLocationSourceError::Fields(source) => <StackLocationFields as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(source, visitor),
            StackLocationSourceError::Storage(_) => Ok(std::ops::ControlFlow::Continue(())),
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

impl precision_wire_model::BufferedSourceConstruction for StackLocation {
    type Value = Self;

    fn construct_buffered(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, StackLocationSourceError>,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, StackLocationSourceError> {
        <Self as precision_wire_model::SourceConstruction>::construct_direct(
            operation,
            source.node(),
        )
    }
}

impl precision_wire_model::BufferedSourceModel for StackLocation {
    type Error = StackLocationSourceError;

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

    #[test]
    fn stack_location_inspection_preserves_field_protocol_failure() {
        use precision_wire_model::{
            ObjectModelError, ProjectionError, SourceFailureClass, SourceModel,
        };

        let source = StackLocationSourceError::Fields(ObjectModelError::Projection(
            ProjectionError::ZeroRoot,
        ));
        assert_eq!(
            StackLocation::classify_source_failure(&source),
            SourceFailureClass::Operational
        );
    }
    #[test]
    fn stack_locations_keep_signed_offsets_and_refuse_empty_storage() {
        for offset in [i64::MIN, -4, 4, i64::MAX] {
            let location = StackLocation::builder()
                .offset(ByteDisplacement::new(offset))
                .size(BitCount::new(u64::MAX))
                .build()
                .unwrap();
            assert_eq!(location.offset().get(), offset);
            assert_eq!(location.size().get(), u64::MAX);
            let json = serde_json::to_string(&location).unwrap();
            assert_eq!(
                serde_json::from_str::<StackLocation>(&json).unwrap(),
                location
            );
        }
        assert_eq!(
            StackLocation::builder()
                .offset(ByteDisplacement::new(0))
                .size(BitCount::new(0))
                .build(),
            Err(StorageError::ZeroStackSize)
        );
        assert!(serde_json::from_str::<StackLocation>(r#"{"offset":"0","size":"0"}"#).is_err());
    }
}
