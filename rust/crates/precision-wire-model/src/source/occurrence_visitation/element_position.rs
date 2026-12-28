use std::{error::Error, ops::ControlFlow};

use super::super::{
    SourceOccurrence, SourcePosition, SourceSequence,
    indexed_source_visitation::IndexedSourceVisitation,
};
use crate::traversal::visitation_protocol::VisitationDelivery;

pub(super) struct ElementPosition<
    'call,
    'source,
    'delivery,
    'account,
    State,
    Domain: Error + 'static,
> {
    pub(super) sequence: &'source SourceSequence<'source>,
    pub(super) indexed: &'call IndexedSourceVisitation,
    pub(super) state: &'call mut State,
    pub(super) visitor:
        fn(&mut State, SourceOccurrence<'source>) -> Result<ControlFlow<()>, Domain>,
    pub(super) delivery: &'call VisitationDelivery<'delivery, 'account, Domain>,
}

pub(super) fn element_position<
    'call,
    'source: 'call,
    'delivery: 'call,
    'account: 'call,
    State: 'call,
    Domain: Error + 'static,
>(
    mut position_state: ElementPosition<'call, 'source, 'delivery, 'account, State, Domain>,
) -> impl FnMut(SourcePosition) -> ControlFlow<()> + 'call {
    move |position| {
        let delivery = position_state.delivery;
        let event = &mut position_state;
        delivery.deliver_event(move || event.deliver(position))
    }
}

impl<State, Domain: Error + 'static> ElementPosition<'_, '_, '_, '_, State, Domain> {
    fn deliver(&mut self, position: SourcePosition) -> Result<ControlFlow<()>, Domain> {
        let occurrence = SourceOccurrence::at(self.sequence, position);
        self.indexed
            .visit_element_state(self.state, self.visitor, occurrence)
    }
}
