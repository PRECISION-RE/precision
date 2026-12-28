use crate::WireText;

use super::{
    BufferedConsumption, SourceContext, SourceNumber, SourceObject, SourceProvider, SourceSequence,
};

/// Borrowed source structure before model conversion or normalization.
#[derive(Debug, Clone, Copy)]
pub enum SourceNode<'source> {
    /// Explicit null.
    Null,
    /// Boolean value.
    Boolean(bool),
    /// Validated numeric spelling without a machine-width conversion.
    Number(&'source str),
    /// Replayable validated numeric spelling without a whole-token string.
    NumberView(&'source dyn SourceNumber),
    /// Validated decoded characters.
    Text(WireText<'source>),
    /// Replayable source elements.
    Sequence(&'source SourceSequence<'source>),
    /// Replayable source members, including duplicates.
    Object(&'source SourceObject<'source>),
}

impl SourceNode<'_> {
    /// Returns the acquired operation proved for this container under the original account.
    ///
    /// A raw container or a normalization belonging to a different account or provider
    /// supplies no proof. Scalars have no container provenance.
    #[must_use]
    pub fn buffered_container_consumption_in(
        self,
        context: &SourceContext<'_>,
    ) -> Option<BufferedConsumption> {
        fn consumption<Provider: SourceProvider + ?Sized>(
            provider: &Provider,
            context: &SourceContext<'_>,
        ) -> Option<BufferedConsumption> {
            provider
                .buffered_normalization()?
                .consumption_in(context, provider)
        }

        match self {
            Self::Object(object) => consumption(object.provider(), context),
            Self::Sequence(sequence) => consumption(sequence.provider(), context),
            _ => None,
        }
    }

    /// Structural kind without scalar conversion.
    #[must_use]
    pub const fn shape(self) -> super::SourceShape {
        match self {
            Self::Null => super::SourceShape::Null,
            Self::Boolean(_) => super::SourceShape::Boolean,
            Self::Number(_) | Self::NumberView(_) => super::SourceShape::Number,
            Self::Text(_) => super::SourceShape::Text,
            Self::Sequence(_) => super::SourceShape::Sequence,
            Self::Object(_) => super::SourceShape::Object,
        }
    }
}
