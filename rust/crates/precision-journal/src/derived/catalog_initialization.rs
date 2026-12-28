use crate::Sequence;

/// Catalog bootstrap state before client admission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CatalogInitialization {
    /// Existing coherent root validated without mutation.
    Existing,
    /// Fresh incarnation and root written in the current transaction.
    Initialized,
    /// Damaged families or namespaces were isolated and the catalogue they left read back whole before the commit.
    Isolated,
    /// Durable canonical prefix must first reach the project tree.
    Pending {
        /// First entry requiring materialization.
        sequence: Sequence,
    },
}
