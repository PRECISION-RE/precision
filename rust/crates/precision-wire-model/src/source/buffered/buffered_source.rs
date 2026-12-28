use super::BufferedConsumption;
use crate::SourceNode;

/// Borrowed representation delivered by the checked acquisition entrance.
///
/// This witness establishes neither model validity nor arbitrary provider/resource admission.
#[derive(Debug, Clone, Copy)]
pub struct BufferedSource<'scope> {
    node: SourceNode<'scope>,
    consumption: BufferedConsumption,
}

impl<'scope> BufferedSource<'scope> {
    pub(in crate::source) fn new(node: SourceNode<'scope>) -> Self {
        Self::with_consumption(node, BufferedConsumption::Owned)
    }

    pub(in crate::source) fn with_consumption(
        node: SourceNode<'scope>,
        consumption: BufferedConsumption,
    ) -> Self {
        Self { node, consumption }
    }

    /// Original acquired-content consumption operation.
    #[must_use]
    pub const fn consumption(self) -> BufferedConsumption {
        self.consumption
    }

    /// Borrowed structure within the original acquired source scope.
    #[must_use]
    pub const fn node(self) -> SourceNode<'scope> {
        self.node
    }
}
