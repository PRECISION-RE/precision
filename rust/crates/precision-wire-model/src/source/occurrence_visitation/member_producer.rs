use std::{error::Error, ops::ControlFlow};

use super::super::{
    SourceObject, SourceOccurrence, SourcePosition,
    indexed_source_visitation::IndexedSourceVisitation,
};
use super::member_position::{MemberPosition, member_position};
use crate::traversal::visitation_protocol::VisitationDelivery;
use crate::{ScopedSourceScratchReceipt, SourceContext, WireText};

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
            MemberPosition<'call, 'source, 'delivery, 'account, State, Domain>,
        ) -> Callback,
        visit: impl FnOnce(&'source SourceObject<'source>, &mut Callback) -> ControlFlow<()>,
    ) -> usize {
        VisitationDelivery::<'_, 'account, Domain>::position_entry_bytes(
            size_of_val(&constructor),
            size_of_val(&visit),
        )
    }
    measure(member_position::<State, Domain>, visit_member_positions)
}

pub(super) struct MemberProducer<'call, 'source, State, Domain> {
    pub(super) object: &'source SourceObject<'source>,
    pub(super) indexed: &'call IndexedSourceVisitation,
    pub(super) state: &'call mut State,
    pub(super) visitor: for<'text> fn(
        &mut State,
        WireText<'text>,
        SourceOccurrence<'source>,
    ) -> Result<ControlFlow<()>, Domain>,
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
    producer: MemberProducer<'call, 'source, State, Domain>,
    delivery: &VisitationDelivery<'_, 'account, Domain>,
    bootstrap: ScopedSourceScratchReceipt<'account>,
) -> ControlFlow<()> {
    let receiving = size_of::<(
        &mut MemberPosition<'_, 'source, '_, '_, State, Domain>,
        WireText<'_>,
        SourcePosition,
    )>();
    let selected = size_of::<(
        &IndexedSourceVisitation,
        &mut State,
        for<'text> fn(
            &mut State,
            WireText<'text>,
            SourceOccurrence<'source>,
        ) -> Result<ControlFlow<()>, Domain>,
        WireText<'_>,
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
        delivery.prepare_positions(member_position::<State, Domain>, visit_member_positions)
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
    let position = MemberPosition {
        object: producer.object,
        indexed: producer.indexed,
        state: &mut *producer.state,
        visitor: producer.visitor,
        delivery,
    };
    delivery.visit_positions(
        preparation,
        event_bytes,
        position,
        member_position::<State, Domain>,
        producer.object,
        visit_member_positions,
    )
}

fn visit_member_positions<Callback>(
    object: &SourceObject<'_>,
    callback: &mut Callback,
) -> ControlFlow<()>
where
    Callback: FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
{
    object.provider().visit_member_positions(callback)
}
