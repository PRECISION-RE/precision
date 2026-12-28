use crate::codec::stored_root::RootStoredMemberContext;

use std::{convert::Infallible, ops::ControlFlow};

use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_wire_model::{Projection, checked_workspace_size, projection_checkpoint};

use super::{
    CanonicalStoredRoot, CanonicalStoredRootMembers, StoredObjectModel,
    positions::{DeclaredPositions, PositionSlots},
    value::checkpoint,
};
use crate::codec::{ScratchReservationError, SourceError};

/// A canonical row with the top-level positions found during its original lexical pass.
pub struct CanonicalStoredObject<
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    Root,
    const N: usize,
> {
    pub(super) root: CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
    pub(super) layout: Option<FieldwiseLayout<'workspace, 'resources, A, N>>,
}

pub(super) struct FieldwiseLayout<
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    const N: usize,
> {
    pub(super) positions: DeclaredPositions<N>,
    pub(super) reservation: MemoryReservation<'workspace, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized, Root, const N: usize> std::fmt::Debug
    for CanonicalStoredObject<'_, '_, '_, A, Root, N>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CanonicalStoredObject")
            .field("span", &self.root.document.span())
            .field(
                "positions",
                &self.layout.as_ref().map(|layout| &layout.positions),
            )
            .finish_non_exhaustive()
    }
}

impl<'source, 'workspace, 'resources, A, Root, const N: usize>
    CanonicalStoredObject<'source, 'workspace, 'resources, A, Root, N>
where
    A: ResourceAdmission + ?Sized,
    Root: StoredObjectModel<N>,
{
    /// Releases the member positions and transfers the verified row.
    #[must_use]
    pub fn into_root(self) -> CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root> {
        self.root
    }

    /// Lends requested members in the caller's order, using the proven declaration where available.
    ///
    /// # Errors
    /// Original resource, projection or fallback source replay refusal.
    pub fn with_source_members<const M: usize>(
        &self,
        names: &[&str; M],
        visitor: &mut dyn FnMut(
            &CanonicalStoredRootMembers<'_, 'source, 'workspace, 'resources, A, M>,
        ) -> ControlFlow<()>,
    ) -> Result<Projection, SourceError<A::Error, Infallible>> {
        self.deliver_members(names, visitor, None)
    }

    /// Releases the declared layout before delivering the selected members.
    ///
    /// The verified root stays available for hashing or independent replay.
    ///
    /// # Errors
    /// Original resource, projection or fallback source replay refusal.
    pub fn with_source_members_releasing_layout<const M: usize>(
        &mut self,
        names: &[&str; M],
        visitor: &mut dyn FnMut(
            &CanonicalStoredRootMembers<'_, 'source, 'workspace, 'resources, A, M>,
        ) -> ControlFlow<()>,
    ) -> Result<Projection, SourceError<A::Error, Infallible>> {
        let layout = self.layout.take();
        self.deliver_members(names, visitor, layout)
    }

    /// Lends the verified declaration in order on the layout's original reservation.
    ///
    /// The layout is consumed. The verified root remains available for hashing.
    ///
    /// # Errors
    /// Original resource, projection or fallback source replay refusal.
    pub fn with_declared_members_releasing_layout(
        &mut self,
        visitor: &mut dyn FnMut(
            &CanonicalStoredRootMembers<'_, 'source, 'workspace, 'resources, A, N>,
        ) -> ControlFlow<()>,
    ) -> Result<Projection, SourceError<A::Error, Infallible>> {
        let Some(FieldwiseLayout {
            reservation,
            positions,
        }) = self.layout.take()
        else {
            return self
                .root
                .with_source_member_context(&Root::MEMBERS, visitor);
        };
        lend_declared_members(
            &self.root.document,
            positions,
            reservation,
            MemberReplyLoan::new(0, false),
            || 0,
            DeclaredPositions::backing_bytes,
            visitor,
        )
    }

    fn deliver_members<const M: usize>(
        &self,
        names: &[&str; M],
        visitor: &mut dyn FnMut(
            &CanonicalStoredRootMembers<'_, 'source, 'workspace, 'resources, A, M>,
        ) -> ControlFlow<()>,
        owned: Option<FieldwiseLayout<'workspace, 'resources, A, N>>,
    ) -> Result<Projection, SourceError<A::Error, Infallible>> {
        let Some(layout) = owned.as_ref().or(self.layout.as_ref()) else {
            return self.root.with_source_member_context(names, visitor);
        };
        let document = &self.root.document;
        let offset = document.span().start;
        if checkpoint(document, offset)?.is_break() {
            return Ok(Projection::Stopped);
        }
        #[expect(clippy::size_of_ref, reason = "the account holds the borrow itself")]
        let workspace = checked_workspace_size(
            0,
            &[
                size_of::<CanonicalStoredRootMembers<'_, 'source, 'workspace, 'resources, A, M>>(),
                size_of::<super::StoredPositions<M>>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<Result<Projection, SourceError<A::Error, Infallible>>>(),
                size_of_val(&names),
                size_of_val(&visitor),
                size_of::<(&str, usize)>(),
                size_of::<bool>(),
            ],
        )
        .map_err(SourceError::from)?;
        let frame = document.memory.reserve(workspace);
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let frame = frame.map_err(|source| SourceError::Admission { offset, source })?;
        let positions = super::StoredPositions::from_slots(|slot| {
            names
                .get(slot)
                .and_then(|name| Root::MEMBERS.iter().position(|member| member == name))
                .and_then(|slot| layout.positions.get(slot))
        });
        let members = CanonicalStoredRootMembers {
            document,
            positions: &positions,
            context: RootStoredMemberContext,
        };
        let retired = owned.is_some();
        drop(owned);
        if retired
            && projection_checkpoint()
                .map_err(SourceError::from)?
                .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let delivered = visitor(&members);
        drop(frame);
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        Ok(delivered.into())
    }
}

pub(super) const fn member_admission_reply_bytes<A: ResourceAdmission + ?Sized>() -> usize {
    size_of::<Result<(), A::Error>>()
        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>()
}

/// Storage lent by the same inspection reply throughout member delivery.
#[derive(Clone, Copy)]
pub(super) struct MemberReplyLoan(usize);

impl MemberReplyLoan {
    const GUARD_BIT: usize = isize::MAX as usize + 1;

    pub(super) fn new(positions: usize, guard_in_reply: bool) -> Self {
        debug_assert!(positions < Self::GUARD_BIT);
        Self(positions | if guard_in_reply { Self::GUARD_BIT } else { 0 })
    }

    fn positions(self) -> usize {
        self.0 & !Self::GUARD_BIT
    }

    fn owned_guard_bytes<A: ResourceAdmission + ?Sized>(self) -> usize {
        if self.0 & Self::GUARD_BIT == 0 {
            size_of::<MemoryReservation<'_, '_, A>>()
        } else {
            0
        }
    }
}

pub(super) fn lend_declared_members<'source, 'workspace, 'resources, A, P, Visit, const N: usize>(
    document: &super::SourceDocument<'source, 'workspace, 'resources, A>,
    positions: P,
    mut reservation: MemoryReservation<'workspace, 'resources, A>,
    loan: MemberReplyLoan,
    pending_reply: impl FnOnce() -> usize,
    backing_bytes: impl FnOnce(&P) -> Option<usize>,
    visitor: &mut Visit,
) -> Result<Projection, SourceError<A::Error, Infallible>>
where
    A: ResourceAdmission + ?Sized,
    P: PositionSlots<N>,
    Visit: FnMut(
            &CanonicalStoredRootMembers<'_, 'source, 'workspace, 'resources, A, N>,
        ) -> ControlFlow<()>
        + ?Sized,
{
    let offset = document.span().start;
    if checkpoint(document, offset)?.is_break() {
        return Ok(Projection::Stopped);
    }
    let backing = backing_bytes(&positions).ok_or_else(|| SourceError::ScratchPreparation {
        offset,
        source: ScratchReservationError::Layout,
    })?;
    let admission = member_admission_reply_bytes::<A>();
    // Admission and its checkpoint finish before the visitor writes its
    // first outcome into the borrowed inspection reply.
    #[expect(clippy::size_of_ref, reason = "the account holds the borrow itself")]
    let selection = admission.saturating_sub(pending_reply())
        + size_of::<(&super::SourceDocument<'_, '_, '_, A>, usize)>()
        + size_of_val(&visitor);
    #[expect(clippy::size_of_ref, reason = "the account holds the borrow itself")]
    let delivery =
        size_of::<CanonicalStoredRootMembers<'_, 'source, 'workspace, 'resources, A, N>>()
            + size_of_val(&visitor);
    let retires_before_reply = loan.positions() != 0
        && reservation
            .workspace()
            .admission()
            .live_memory_admission_is_passive();
    let completion_reply = if retires_before_reply {
        size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>()
    } else {
        size_of::<Result<Projection, SourceError<A::Error, Infallible>>>()
    };
    let completing = size_of::<ControlFlow<()>>() + completion_reply;
    // The selected view ends before its completion reply is constructed.
    // During admission the source keeps its offsets and the original refusal.
    let workspace = checked_workspace_size(
        0,
        &[
            size_of::<P>() - loan.positions(),
            backing,
            loan.owned_guard_bytes::<A>(),
            selection.max(delivery),
        ],
    )
    .map_err(SourceError::from)?
    .max((completing + loan.owned_guard_bytes::<A>()) as u64);
    let additional = workspace.saturating_sub(reservation.retained_bytes());
    let admitted = reservation.grow(additional);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    admitted.map_err(|source| SourceError::Admission { offset, source })?;
    let delivered = visitor(&CanonicalStoredRootMembers {
        document,
        positions: &positions,
        context: RootStoredMemberContext,
    });
    drop(positions);
    let retained = (completing + loan.owned_guard_bytes::<A>()) as u64;
    let released = reservation.shrink(reservation.retained_bytes() - retained);
    debug_assert!(released);
    let checked = projection_checkpoint();
    // The passive lender keeps the original fixed checkpoint result.
    // Construct the enclosing source reply after retiring this grant.
    if retires_before_reply {
        drop(reservation);
    }
    if checked.map_err(SourceError::from)?.is_break() {
        return Ok(Projection::Stopped);
    }
    Ok(delivered.into())
}

#[cfg(test)]
mod tests {
    use precision_binary_model::InputIdentity;
    use precision_journal_model::{AnalysisRevision, Sequence};
    use precision_resource_bounds::{ResourceBounds, ScopedMemory};

    use super::*;
    use crate::{EmissionMode, StoredRootError, encode_record, open_stored_object_with_members};

    #[test]
    fn malformed_sources_precede_layout_admission() {
        use crate::{StoredObjectObservation, inspect_stored_object_observing_in};

        for (bytes, budget) in [(b"x".as_slice(), 0), (b"{", 1)] {
            let bounds = ResourceBounds::builder().pass_memory_bytes(budget).build();
            let memory = ScopedMemory::new(&bounds);
            let result = open_stored_object_with_members::<AnalysisRevision, _, 4>(
                bytes,
                EmissionMode::Record,
                &memory,
            );
            assert!(matches!(
                result,
                Err(StoredRootError::Source {
                    source: SourceError::Lexical { offset: 0, .. } | SourceError::Grammar(_),
                })
            ));
            assert_eq!(memory.retained_bytes(), 0);
            let mut observation = StoredObjectObservation::<4, AnalysisRevision>::default();
            let observed = size_of_val(&observation) as u64;
            let bounds = ResourceBounds::builder()
                .pass_memory_bytes(budget + observed)
                .build();
            let memory = ScopedMemory::new(&bounds);
            let pending = memory.reserve(observed).unwrap();
            let refused = inspect_stored_object_observing_in::<AnalysisRevision, _, 4, ()>(
                bytes,
                EmissionMode::Record,
                memory.reserve(0).unwrap(),
                &["view", "derived", "absent", "view"],
                observation.in_pending_result(usize::try_from(observed).unwrap(), &pending),
                |_, _| panic!("malformed source reached inspection"),
            );
            assert!(matches!(
                refused,
                Err(StoredRootError::Source {
                    source: SourceError::Lexical { offset: 0, .. } | SourceError::Grammar(_),
                })
            ));
            assert_eq!(memory.retained_bytes(), observed);
            drop(pending);
            assert_eq!(memory.retained_bytes(), 0);
        }
    }

    #[test]
    fn reordered_delivery_reuses_the_original_position_loan() {
        use super::super::positions::{
            CompactLayout, CompactScalarMember, FieldwisePositions, ObservedStoredPositions,
            RequestedPositions,
        };
        use precision_wire_model::SourcePosition;

        struct Declaration;
        impl CompactLayout for Declaration {
            const SCALAR_OBJECTS: &'static [CompactScalarMember] = &[];
            const ROOT_MEMBERS: &'static [&'static str] = &["first", "second"];
        }

        let bytes = br#"{"first":null,"second":null}"#;
        let requested = ["second", "first"];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let document = super::super::SourceDocument::parse(bytes, &memory).unwrap();
        let sibling = memory.reserve(19).unwrap();
        let positions_bytes = size_of::<ObservedStoredPositions<2>>();
        let mut active = [0_u64; 2];

        for (loan, used) in [0, positions_bytes].into_iter().zip(&mut active) {
            let caller = memory.reserve(loan as u64).unwrap();
            let layout = memory.reserve(0).unwrap();
            let mut positions = ObservedStoredPositions::<2>::empty();
            let second = br#"{"first":null,"second":"#.len();
            positions.set(0, Some(SourcePosition::new(br#"{"first":"#.len())));
            positions.set(1, Some(SourcePosition::new(second)));
            let aliases = RequestedPositions::<_, Declaration, 2> {
                positions,
                requested: &requested,
                declaration: std::marker::PhantomData,
            };
            let delivered = lend_declared_members(
                &document,
                aliases,
                layout,
                MemberReplyLoan::new(loan, false),
                || 0,
                |_| Some(0),
                &mut |members| {
                    *used = memory.retained_bytes();
                    assert_eq!(
                        members.positions.get(0).map(SourcePosition::value),
                        Some(second)
                    );
                    assert_eq!(members.is_null(1), Some(true));
                    ControlFlow::Continue(())
                },
            )
            .unwrap();
            assert_eq!(delivered, Projection::Completed);
            assert_eq!(memory.retained_bytes(), 19 + loan as u64);
            drop(caller);
        }
        assert_eq!(active[0], active[1]);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn verified_members_lend_original_positions_in_caller_order() {
        let view = InputIdentity::of_content(b"view");
        let incarnation = InputIdentity::of_content(b"incarnation");
        let revision = AnalysisRevision {
            canonical: Sequence::new(7),
            derived: Sequence::new(5),
            incarnation,
            view,
        };
        let bytes = encode_record(&revision).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(23).unwrap();
        let ControlFlow::Continue(mut row) = open_stored_object_with_members::<
            AnalysisRevision,
            _,
            4,
        >(&bytes, EmissionMode::Record, &memory)
        .unwrap() else {
            panic!("revision must be verified")
        };
        assert!(row.layout.is_some());
        let retained = memory.retained_bytes();
        assert!(retained > 23);
        let selected = ["view", "absent", "incarnation", "view"];
        let mut active = Vec::new();
        let mut verify =
            |fields: &CanonicalStoredRootMembers<'_, '_, '_, '_, ResourceBounds, 4>| {
                active.push(memory.retained_bytes());
                assert_eq!(
                    fields.read_sha256_literal(0).unwrap(),
                    ControlFlow::Continue(Some(view))
                );
                assert_eq!(fields.is_null(1), None);
                assert_eq!(
                    fields.read_sha256_literal(2).unwrap(),
                    ControlFlow::Continue(Some(incarnation))
                );
                assert_eq!(
                    fields.read_sha256_literal(3).unwrap(),
                    ControlFlow::Continue(Some(view))
                );
                ControlFlow::Continue(())
            };
        let projected = row.with_source_members(&selected, &mut verify).unwrap();
        assert_eq!(projected, Projection::Completed);
        assert_eq!(memory.retained_bytes(), retained);
        let projected = row
            .with_source_members_releasing_layout(&selected, &mut verify)
            .unwrap();
        assert_eq!(projected, Projection::Completed);
        assert_eq!(active[0] - active[1], retained - 23);
        assert!(row.layout.is_none());
        assert_eq!(row.into_root().identity_bytes(), bytes);
        assert_eq!(memory.retained_bytes(), 23);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn direct_inspection_retains_the_root_after_releasing_verified_positions() {
        use crate::inspect_stored_object_in;

        let view = InputIdentity::of_content(b"view");
        let revision = AnalysisRevision {
            canonical: Sequence::new(7),
            derived: Sequence::new(5),
            incarnation: InputIdentity::of_content(b"incarnation"),
            view,
        };
        let bytes = encode_record(&revision).unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(17).unwrap();
        let requested = ["view", "derived", "absent", "view"];
        let opened = inspect_stored_object_in::<AnalysisRevision, _, 4, _>(
            &bytes,
            EmissionMode::Record,
            memory.reserve(0).unwrap(),
            &requested,
            |grant, replay| {
                let mut observed = None;
                let mut receive =
                    |members: &CanonicalStoredRootMembers<'_, '_, '_, '_, ResourceBounds, 4>| {
                        use super::super::StoredFieldsContext;
                        assert_eq!(members.context.depth(), 1);
                        assert!(members.context.is_canonical());
                        observed = members
                            .read_sha256_literal(0)
                            .unwrap()
                            .continue_value()
                            .flatten();
                        assert_eq!(members.is_null(2), None);
                        assert_eq!(
                            members
                                .read_sha256_literal(3)
                                .unwrap()
                                .continue_value()
                                .flatten(),
                            observed
                        );
                        ControlFlow::Continue(())
                    };
                assert_eq!(replay(&mut receive).unwrap(), Projection::Completed);
                assert_eq!(memory.retained_bytes(), 17 + grant.retained_bytes());
                observed
            },
        )
        .unwrap();
        let ControlFlow::Continue((root, grant, observed)) = opened else {
            panic!("verified object did not reach the member inspector");
        };
        assert_eq!(observed, Some(view));
        assert_eq!(root.identity_bytes(), bytes);
        drop(grant);
        let mut noncanonical = vec![b' '];
        noncanonical.extend_from_slice(&bytes);
        let refused = inspect_stored_object_in::<AnalysisRevision, _, 4, ()>(
            &noncanonical,
            EmissionMode::Record,
            memory.reserve(0).unwrap(),
            &requested,
            |_, _| panic!("canonical comparison must precede member inspection"),
        );
        assert!(matches!(refused, Err(StoredRootError::NotCanonical)));
        assert_eq!(memory.retained_bytes(), 17);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
