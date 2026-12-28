use crate::{SourceNode, SourceVisitor};

pub(super) type SourceProjectionConsumer<'node, 'call, 'visitor> =
    (SourceNode<'node>, &'call mut SourceVisitor<'visitor>);
