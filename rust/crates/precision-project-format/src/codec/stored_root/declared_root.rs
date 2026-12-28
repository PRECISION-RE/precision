use std::{convert::Infallible, error::Error, ops::ControlFlow};

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{SourcePosition, checked_workspace_size, projection_checkpoint};

use super::positions::FieldwisePositions;
use super::{SourceDocument, StoredPositions};
use crate::codec::{CheckedSourceEvent, SourceError, SourceKind};

/// Positions in one named object whose fields are in declared order.
pub(super) struct ObservedMembers<const N: usize, Positions = StoredPositions<N>> {
    pub(super) rejected: bool,
    start: StoredPositions<1>,
    positions: Positions,
    next: usize,
    pending: bool,
}

impl<const N: usize, Positions: FieldwisePositions<N>> Default for ObservedMembers<N, Positions> {
    fn default() -> Self {
        Self {
            rejected: false,
            start: StoredPositions::empty(),
            positions: Positions::empty(),
            next: 0,
            pending: false,
        }
    }
}

impl<const N: usize, Positions: FieldwisePositions<N>> ObservedMembers<N, Positions> {
    pub(super) fn start(&self) -> Option<SourcePosition> {
        self.start.get(0)
    }

    pub(super) fn set_start(&mut self, position: SourcePosition) {
        self.start.set(0, Some(position));
    }

    pub(super) fn pending_slot(&self) -> Option<usize> {
        self.pending.then(|| self.next - 1)
    }

    pub(super) fn observe(
        &mut self,
        bytes: &[u8],
        event: &CheckedSourceEvent<'_>,
        names: &[&str; N],
    ) -> Option<usize> {
        if self.rejected || self.start().is_none() {
            return None;
        }
        if event.member_name {
            let literal = bytes
                .get(event.span.clone())
                .and_then(|bytes| bytes.strip_prefix(b"\"")?.strip_suffix(b"\""));
            let slot = names[self.next..]
                .iter()
                .position(|name| literal == Some(name.as_bytes()))
                .map(|slot| self.next + slot);
            self.pending = slot.is_some();
            self.rejected = slot.is_none();
            if let Some(slot) = slot {
                self.next = slot + 1;
            }
            return None;
        }
        if matches!(
            SourceKind::from(&event.token),
            SourceKind::Null
                | SourceKind::Boolean
                | SourceKind::Number
                | SourceKind::String
                | SourceKind::Array
                | SourceKind::Object
        ) && let Some(slot) = self.pending_slot()
        {
            self.positions
                .set(slot, Some(SourcePosition::new(event.span.start)));
            self.pending = false;
            return Some(slot);
        }
        None
    }

    pub(super) fn positions_at(&self, start: SourcePosition) -> Option<&Positions> {
        (self.start() == Some(start) && !self.rejected).then_some(&self.positions)
    }
}

pub(super) struct DeclaredLayout<
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    const N: usize,
> {
    pub(super) positions: StoredPositions<N>,
    pub(super) reservation: MemoryReservation<'workspace, 'resources, A>,
}

type Parsed<'source, 'workspace, 'resources, A, C, const N: usize> = (
    SourceDocument<'source, 'workspace, 'resources, A, C>,
    Option<DeclaredLayout<'workspace, 'resources, A, N>>,
    Option<MemoryReservation<'workspace, 'resources, A>>,
);

type SourceResult<A, C, T> = Result<ControlFlow<(), T>, SourceError<A, Infallible, C>>;

/// Remembers an exact root layout during the mandatory checked lexical pass.
pub(super) fn parse_declared<'source, 'workspace, 'resources, A, C, const N: usize>(
    bytes: &'source [u8],
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    names: &[&str; N],
) -> SourceResult<A::Error, C, Parsed<'source, 'workspace, 'resources, A, C, N>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    if SourceDocument::<'_, '_, '_, A, C>::start_checked_parse(checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    parse_declared_started(bytes, memory, checkpoint, names, |_, _| {})
}

/// Records positions during the lexical pass after the initial checkpoint.
pub(super) fn parse_declared_started<'source, 'workspace, 'resources, A, C, const N: usize>(
    bytes: &'source [u8],
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    names: &[&str; N],
    mut observe: impl FnMut(&[u8], &CheckedSourceEvent<'source>),
) -> SourceResult<A::Error, C, Parsed<'source, 'workspace, 'resources, A, C, N>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let retained = size_of::<DeclaredLayout<'workspace, 'resources, A, N>>() as u64;
    let transfer_bytes = size_of::<SourceResult<A::Error, C, Parsed<'_, '_, '_, A, C, N>>>() as u64;
    let workspace = checked_workspace_size(
        0,
        &[
            size_of::<Observation<N>>(),
            size_of::<(&mut Observation<N>, &[&str; N], &[u8])>(),
            size_of_val(&observe),
            size_of::<
                &mut dyn FnMut(
                    CheckedSourceEvent<'_>,
                    &dyn Fn() -> ControlFlow<()>,
                ) -> ControlFlow<()>,
            >(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(SourceError::from)?
    .max(retained);
    let frame = memory.reserve(workspace);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = frame.map_err(|source| SourceError::Admission { offset: 0, source })?;
    let mut observation = Observation {
        positions: StoredPositions::empty(),
        next: 0,
        object: false,
        matching: true,
    };
    let ControlFlow::Continue((document, document_memory)) =
        SourceDocument::parse_checked_started(bytes, memory, checkpoint, &mut |event, _| {
            observe(bytes, &event);
            observation.observe(bytes, names, event);
            ControlFlow::Continue(())
        })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let layout = if observation.object && observation.matching && observation.next == N {
        let released = frame.shrink(workspace - retained);
        debug_assert!(released);
        Some(DeclaredLayout {
            positions: observation.positions,
            reservation: frame,
        })
    } else {
        drop(frame);
        None
    };
    let retained = if layout.is_some() { retained } else { 0 };
    let document_bytes = (size_of_val(&document) + size_of_val(&document_memory)) as u64;
    let transfer = memory.reserve(transfer_bytes - retained - document_bytes);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _transfer = transfer.map_err(|source| SourceError::Admission {
        offset: document.span().start,
        source,
    })?;
    Ok(ControlFlow::Continue((
        document,
        layout,
        Some(document_memory),
    )))
}

struct Observation<const N: usize> {
    positions: StoredPositions<N>,
    next: usize,
    object: bool,
    matching: bool,
}

impl<const N: usize> Observation<N> {
    fn observe(&mut self, bytes: &[u8], names: &[&str; N], event: CheckedSourceEvent<'_>) {
        let kind = SourceKind::from(&event.token);
        if event.depth == 0 && kind == SourceKind::Object {
            self.object = true;
        }
        if !self.object || !self.matching || event.depth != 1 {
            return;
        }
        if event.member_name {
            let literal = bytes
                .get(event.span)
                .and_then(|bytes| bytes.strip_prefix(b"\"")?.strip_suffix(b"\""));
            self.matching = names
                .get(self.next)
                .is_some_and(|name| literal == Some(name.as_bytes()));
            return;
        }
        if matches!(
            kind,
            SourceKind::Null
                | SourceKind::Boolean
                | SourceKind::Number
                | SourceKind::String
                | SourceKind::Array
                | SourceKind::Object
        ) {
            if self.next == N {
                self.matching = false;
                return;
            }
            self.positions
                .set(self.next, Some(SourcePosition::new(event.span.start)));
            self.next += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use precision_resource_bounds::ResourceBounds;

    use super::*;

    #[test]
    fn lexical_pass_records_exact_positions_without_another_checkpoint() {
        let bytes = br#" {"content":{"ignored":{"child":3}},"id":"value","status":null}"#;
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let calls = Cell::new(0);
        let checkpoint = || {
            calls.set(calls.get() + 1);
            Ok::<(), Infallible>(())
        };
        assert!(
            SourceDocument::parse_checked(bytes, &memory, &checkpoint)
                .unwrap()
                .is_continue()
        );
        let full_calls = calls.replace(0);
        let ControlFlow::Continue((document, Some(layout), Some(document_memory))) =
            parse_declared(bytes, &memory, &checkpoint, &["content", "id", "status"]).unwrap()
        else {
            panic!("ordered declaration was not recognized")
        };
        assert_eq!(calls.get(), full_calls);
        let [content, id, status] =
            std::array::from_fn(|slot| layout.positions.get(slot).unwrap().value());
        assert!(bytes[content..].starts_with(b"{\"ignored\""));
        assert!(bytes[id..].starts_with(b"\"value\""));
        assert!(bytes[status..].starts_with(b"null"));
        drop(layout);
        assert_eq!(
            memory.retained_bytes(),
            (size_of_val(&document) + size_of_val(&document_memory)) as u64
        );
        drop(document_memory);
        assert_eq!(memory.retained_bytes(), 0);
        for other in [
            br#"{"id":1,"content":2,"status":3}"#.as_slice(),
            br#"{"content":1,"i\u0064":2,"status":3}"#,
            br#"{"content":1,"id":2,"id":3}"#,
            br"[1,2,3]",
        ] {
            assert!(matches!(
                parse_declared(other, &memory, &checkpoint, &["content", "id", "status"]).unwrap(),
                ControlFlow::Continue((_, None, _))
            ));
            assert_eq!(memory.retained_bytes(), 0);
        }
    }
}
