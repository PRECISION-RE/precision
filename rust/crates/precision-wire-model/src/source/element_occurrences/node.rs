use std::{error::Error, ops::ControlFlow};

use crate::{SourceNode, SourceOccurrence};

pub(super) type ElementNode<'call, 'source, Visitor> =
    (&'call mut Visitor, SourceOccurrence<'source>);

pub(super) fn from_state<'call, 'source: 'call, E: Error + 'static, Visitor>(
    state: ElementNode<'call, 'source, Visitor>,
) -> impl FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E> + 'call
where
    Visitor: 'call + FnMut(SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    move |node| (state.0)(state.1, node)
}
