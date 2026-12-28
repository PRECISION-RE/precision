use super::SourceNode;
use crate::{BufferedSource, StagedSource};

/// One entrance a model declares for its source: the direct node, the staged preparation or the acquired buffer.
pub(crate) enum ModelEntrance<'node, 'scope> {
    /// A node delivered directly by the format entrance.
    Direct(SourceNode<'node>),
    /// A representation prepared by the staging operation of the format entrance.
    Staged(StagedSource<'scope>),
    /// A complete owned acquisition of the source.
    Acquired(BufferedSource<'scope>),
}
