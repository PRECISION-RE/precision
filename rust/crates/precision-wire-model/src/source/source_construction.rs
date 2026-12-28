use super::{ModelProjectionError, SourceModel, SourceNode};
use crate::{
    BufferedAcquisitionError, BufferedSource, BufferedSourceError, SourceStagingError, StagedSource,
};

/// Typed construction of a bounded owned value from the entrances its model declares.
///
/// A constructed value is projected from the owned value it built, so construction and projection
/// share one acceptance path.
/// Only bounded values implement this capability; an unbounded value is never materialized.
/// A checked constructor transfers its failure before releasing its final local source grant.
pub trait SourceConstruction: SourceModel + Sized {
    /// Owned value the model constructs; a wrapper model constructs the value it wraps.
    type Value;

    /// Builds the owned value from one direct source node.
    /// A stopped source returns `ControlFlow::Break` without a value.
    ///
    /// # Errors
    /// Original model refusal of the node.
    fn construct_direct(
        operation: &crate::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self::Value>, Self::Error>;

    /// Builds the owned value from a staged preparation; refused unless the model declares it.
    /// A stopped source returns `ControlFlow::Break` without a value.
    ///
    /// # Errors
    /// Unsupported staged construction or original model refusal.
    fn construct_staged(
        _operation: &crate::ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        _: StagedSource<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self::Value>, ModelProjectionError<Self::Error>> {
        Err(ModelProjectionError::Staging {
            source: SourceStagingError::UnsupportedModel {
                target: std::any::type_name::<Self>(),
            },
        })
    }

    /// Builds the owned value from an acquired buffer; refused unless the model declares it.
    /// A stopped source returns `ControlFlow::Break` without a value.
    ///
    /// # Errors
    /// Unsupported acquired construction or original model refusal.
    fn construct_acquired(
        _operation: &crate::ModelOperation<'_, '_, '_, ModelProjectionError<Self::Error>>,
        _: BufferedSource<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self::Value>, ModelProjectionError<Self::Error>> {
        Err(ModelProjectionError::Acquisition {
            source: BufferedSourceError::Acquisition(BufferedAcquisitionError::UnsupportedModel {
                target: std::any::type_name::<Self>(),
            }),
        })
    }

    /// Owned value accepted for an implicitly missing field; None requires the field.
    fn construct_missing() -> Option<Self::Value> {
        None
    }
}
