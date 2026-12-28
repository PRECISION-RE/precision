use super::constants::X86_LAST_BANK_INDEX;
use super::error::RegisterIndexError;
use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, ModelOperation, ModelVisitor,
    Projection, SourceConstruction, SourceModel, SourceNode, WireValue,
};
use serde::{Deserialize, Serialize};

/// Refusal of an x86 register index source: not an integer, or outside the IA-32 bank.
#[derive(Debug, thiserror::Error)]
pub enum X86RegisterIndexSourceError {
    /// The source is not an unsigned integer.
    #[error("x86 register index source is not an integer")]
    Integer(#[source] <u8 as SourceModel>::Error),
    /// The integer is not a bank index.
    #[error("x86 register index source is outside the bank")]
    Index(#[from] RegisterIndexError),
}

/// Index of an IA-32 x87, MMX or XMM register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct X86RegisterIndex(u8);

impl WireValue for X86RegisterIndex {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.0, visitor)
    }
}

impl X86RegisterIndex {
    /// Architectural bank index.
    ///
    /// # Errors
    ///
    /// [`RegisterIndexError`] when the index exceeds the IA-32 bank.
    pub const fn new(index: u8) -> Result<Self, RegisterIndexError> {
        if index <= X86_LAST_BANK_INDEX {
            Ok(Self(index))
        } else {
            Err(RegisterIndexError {
                index,
                last: X86_LAST_BANK_INDEX,
            })
        }
    }

    /// Zero-based bank index.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}
impl TryFrom<u8> for X86RegisterIndex {
    type Error = RegisterIndexError;
    fn try_from(index: u8) -> Result<Self, Self::Error> {
        Self::new(index)
    }
}
impl From<X86RegisterIndex> for u8 {
    fn from(index: X86RegisterIndex) -> Self {
        index.get()
    }
}

impl SourceConstruction for X86RegisterIndex {
    type Value = Self;

    fn construct_direct(
        operation: &ModelOperation<'_, '_, '_, X86RegisterIndexSourceError>,
        source: SourceNode<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, X86RegisterIndexSourceError> {
        // TODO: Admit child mapping and result carriers before constructing them.
        let std::ops::ControlFlow::Continue(raw) = operation
            .with_child(X86RegisterIndexSourceError::Integer, |child| {
                <u8 as SourceConstruction>::construct_direct(child, source)
            })?
        else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        match Self::new(raw) {
            Ok(value) => Ok(std::ops::ControlFlow::Continue(value)),
            Err(source) => operation
                .fail(X86RegisterIndexSourceError::Index(source))
                .map(|_| std::ops::ControlFlow::Break(())),
        }
    }
}

impl SourceModel for X86RegisterIndex {
    type Error = X86RegisterIndexSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        match source {
            X86RegisterIndexSourceError::Integer(source) => {
                <u8 as SourceModel>::classify_source_failure(source)
            }
            X86RegisterIndexSourceError::Index(_) => {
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
            X86RegisterIndexSourceError::Integer(source) => {
                <u8 as SourceModel>::visit_source_failure_diagnostics(source, visitor)
            }
            X86RegisterIndexSourceError::Index(_) => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    fn with_source(
        operation: &ModelOperation<'_, '_, '_, X86RegisterIndexSourceError>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let std::ops::ControlFlow::Continue(value) =
            <Self as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        let outcome = visitor(&value);
        if !matches!(
            precision_wire_model::projection_checkpoint(),
            Ok(std::ops::ControlFlow::Continue(()))
        ) {
            return Ok(Projection::Stopped);
        }
        Ok(outcome.into())
    }
}

impl BufferedSourceConstruction for X86RegisterIndex {
    type Value = Self;

    fn construct_buffered(
        operation: &ModelOperation<'_, '_, '_, X86RegisterIndexSourceError>,
        source: BufferedSource<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, X86RegisterIndexSourceError> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

impl BufferedSourceModel for X86RegisterIndex {
    type Error = X86RegisterIndexSourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <Self as SourceModel>::classify_source_failure(source)
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        <Self as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_buffered_source(
        operation: &ModelOperation<'_, '_, '_, X86RegisterIndexSourceError>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let std::ops::ControlFlow::Continue(value) =
            <Self as BufferedSourceConstruction>::construct_buffered(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        let outcome = visitor(&value);
        if !matches!(
            precision_wire_model::projection_checkpoint(),
            Ok(std::ops::ControlFlow::Continue(()))
        ) {
            return Ok(Projection::Stopped);
        }
        Ok(outcome.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_classification_preserves_domain_and_protocol_distinction() {
        use precision_wire_model::{ProjectionError, ScalarSourceError, SourceFailureClass};

        let domain = X86RegisterIndexSourceError::Index(RegisterIndexError {
            index: X86_LAST_BANK_INDEX + 1,
            last: X86_LAST_BANK_INDEX,
        });
        let protocol = X86RegisterIndexSourceError::Integer(ScalarSourceError::Projection(
            ProjectionError::ZeroRoot,
        ));
        assert_eq!(
            X86RegisterIndex::classify_source_failure(&domain),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            X86RegisterIndex::classify_source_failure(&protocol),
            SourceFailureClass::Operational
        );
    }

    #[test]
    fn ia32_bank_indices_are_checked_in_construction_and_deserialization() {
        for index in 0..=X86_LAST_BANK_INDEX {
            let register = X86RegisterIndex::new(index).unwrap();
            assert_eq!(register.get(), index);
            assert_eq!(
                serde_json::from_str::<X86RegisterIndex>(&index.to_string()).unwrap(),
                register
            );
        }
        for index in [8, u8::MAX] {
            assert_eq!(
                X86RegisterIndex::new(index),
                Err(RegisterIndexError { index, last: 7 })
            );
            assert!(serde_json::from_str::<X86RegisterIndex>(&index.to_string()).is_err());
        }
    }
}
