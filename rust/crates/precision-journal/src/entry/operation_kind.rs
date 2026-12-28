use serde::{Deserialize, Serialize};

use crate::numbering::Sequence;

/// What produced an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OperationKind {
    /// An edit of claims made through a surface or a pass.
    Edit,
    /// The inverse of an earlier entry, appended by an undo or by the redo of an undo.
    Revert {
        /// Entry the change reverses.
        of: Sequence,
    },
    /// The import of a change made to the tree outside the daemon, such as a `git checkout`.
    ExternalImport,
    /// Qualified forward transition of the canonical format marker.
    FormatMigration,
}
