use std::{error::Error, ops::ControlFlow};

use crate::{SourceNode, SourceOccurrence, WireText};

pub(super) type MemberNode<'call, 'text, 'source, Visitor> = (
    &'call mut Visitor,
    WireText<'text>,
    SourceOccurrence<'source>,
);

pub(super) fn from_state<'call, 'text: 'call, 'source: 'call, E: Error + 'static, Visitor>(
    state: MemberNode<'call, 'text, 'source, Visitor>,
) -> impl FnMut(SourceNode<'_>) -> Result<ControlFlow<()>, E> + 'call
where
    Visitor: 'call
        + FnMut(WireText<'_>, SourceOccurrence<'source>, SourceNode<'_>) -> Result<ControlFlow<()>, E>,
{
    move |node| (state.0)(state.1, state.2, node)
}
