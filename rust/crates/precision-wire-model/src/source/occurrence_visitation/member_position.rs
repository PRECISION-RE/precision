use std::{error::Error, ops::ControlFlow};

use super::super::{
    SourceObject, SourceOccurrence, SourcePosition,
    indexed_source_visitation::IndexedSourceVisitation,
};
use crate::WireText;
use crate::traversal::visitation_protocol::VisitationDelivery;

pub(super) struct MemberPosition<
    'call,
    'source,
    'delivery,
    'account,
    State,
    Domain: Error + 'static,
> {
    pub(super) object: &'source SourceObject<'source>,
    pub(super) indexed: &'call IndexedSourceVisitation,
    pub(super) state: &'call mut State,
    pub(super) visitor: for<'text> fn(
        &mut State,
        WireText<'text>,
        SourceOccurrence<'source>,
    ) -> Result<ControlFlow<()>, Domain>,
    pub(super) delivery: &'call VisitationDelivery<'delivery, 'account, Domain>,
}

pub(super) fn member_position<
    'call,
    'source: 'call,
    'delivery: 'call,
    'account: 'call,
    State: 'call,
    Domain: Error + 'static,
>(
    mut position_state: MemberPosition<'call, 'source, 'delivery, 'account, State, Domain>,
) -> impl FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()> + 'call {
    move |name, position| {
        let delivery = position_state.delivery;
        let event = &mut position_state;
        delivery.deliver_event(move || event.deliver(name, position))
    }
}

impl<State, Domain: Error + 'static> MemberPosition<'_, '_, '_, '_, State, Domain> {
    fn deliver(
        &mut self,
        name: WireText<'_>,
        position: SourcePosition,
    ) -> Result<ControlFlow<()>, Domain> {
        let occurrence = SourceOccurrence::at(self.object, position);
        self.indexed
            .visit_member_state(self.state, self.visitor, name, occurrence)
    }
}
