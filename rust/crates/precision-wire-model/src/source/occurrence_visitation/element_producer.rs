use std::{error::Error, ops::ControlFlow};

use super::super::{
    SourceOccurrence, SourcePosition, SourceSequence,
    indexed_source_visitation::IndexedSourceVisitation,
};
use super::element_position::{ElementPosition, element_position};
use crate::traversal::visitation_protocol::VisitationDelivery;
use crate::{ScopedSourceScratchReceipt, SourceContext};

pub(super) fn position_entry_bytes<State, Domain: Error + 'static>() -> usize {
    fn measure<
        'call,
        'source: 'call,
        'delivery: 'call,
        'account: 'delivery,
        State: 'call,
        Domain: Error + 'static,
        Callback,
    >(
        constructor: impl FnOnce(
            ElementPosition<'call, 'source, 'delivery, 'account, State, Domain>,
        ) -> Callback,
        visit: impl FnOnce(&'source SourceSequence<'source>, &mut Callback) -> ControlFlow<()>,
    ) -> usize {
        VisitationDelivery::<'_, 'account, Domain>::position_entry_bytes(
            size_of_val(&constructor),
            size_of_val(&visit),
        )
    }
    measure(element_position::<State, Domain>, visit_element_positions)
}

pub(super) struct ElementProducer<'call, 'source, State, Domain> {
    pub(super) sequence: &'source SourceSequence<'source>,
    pub(super) indexed: &'call IndexedSourceVisitation,
    pub(super) state: &'call mut State,
    pub(super) visitor:
        fn(&mut State, SourceOccurrence<'source>) -> Result<ControlFlow<()>, Domain>,
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "the callback that receives this value owns it"
)]
pub(super) fn visit<
    'call,
    'source: 'call,
    'account: 'call,
    State: 'call,
    Domain: Error + 'static,
>(
    producer: ElementProducer<'call, 'source, State, Domain>,
    delivery: &VisitationDelivery<'_, 'account, Domain>,
    bootstrap: ScopedSourceScratchReceipt<'account>,
) -> ControlFlow<()> {
    let receiving = size_of::<(
        &mut ElementPosition<'_, 'source, '_, '_, State, Domain>,
        SourcePosition,
    )>();
    let selected = size_of::<(
        &IndexedSourceVisitation,
        &mut State,
        fn(&mut State, SourceOccurrence<'source>) -> Result<ControlFlow<()>, Domain>,
        SourceOccurrence<'source>,
    )>();
    let event_bytes = receiving
        .max(selected)
        .saturating_add(size_of::<ControlFlow<()>>())
        .saturating_add(size_of::<&SourceContext<'_>>())
        .saturating_add(size_of::<&VisitationDelivery<'_, '_, Domain>>())
        .saturating_add(size_of::<crate::traversal::root_scope::OccurrenceScope>())
        .saturating_add(size_of::<Option<crate::ProjectionError>>())
        .saturating_add(size_of::<bool>())
        .saturating_add(size_of::<usize>());
    let Ok(ControlFlow::Continue(preparation)) =
        delivery.prepare_positions(element_position::<State, Domain>, visit_element_positions)
    else {
        return ControlFlow::Break(());
    };
    drop(bootstrap);
    if !matches!(
        crate::projection_checkpoint(),
        Ok(ControlFlow::Continue(()))
    ) {
        return ControlFlow::Break(());
    }
    let position = ElementPosition {
        sequence: producer.sequence,
        indexed: producer.indexed,
        state: &mut *producer.state,
        visitor: producer.visitor,
        delivery,
    };
    delivery.visit_positions(
        preparation,
        event_bytes,
        position,
        element_position::<State, Domain>,
        producer.sequence,
        visit_element_positions,
    )
}

fn visit_element_positions<Callback>(
    sequence: &SourceSequence<'_>,
    callback: &mut Callback,
) -> ControlFlow<()>
where
    Callback: FnMut(SourcePosition) -> ControlFlow<()>,
{
    sequence.provider().visit_element_positions(callback)
}
