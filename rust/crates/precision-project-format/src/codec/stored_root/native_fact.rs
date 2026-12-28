use std::{convert::Infallible, error::Error, ops::ControlFlow};

use precision_binary_model::{FileOffset, ImageStage, StageAddress, StageRange, VirtualAddress};
use precision_bounded_text::TextKind;
use precision_claims::{
    ClaimContent, CommentKind, CrossReference, CrossReferenceKind, FactValue, Membership,
    ReferenceAssertion, ReturnBehavior, SetExtent, StoredNativeSequence, StoredNativeValue,
};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_wire_model::{
    ModelProjectionError, Projection, ProjectionError, SourceContext, SourceModel, SourcePosition,
    checked_workspace_size, projection_checkpoint,
};

use super::{
    element::{read_canonical_decimal, read_stage, read_stage_address},
    value::{checkpoint, checkpoint_reply_bytes},
};
use crate::codec::{
    CheckedEmissionError, EmissionError, EmissionSink, ModelSourceError, SourceDocument,
    SourceError, StoredRootError,
};

type ContentError = <ClaimContent as SourceModel>::Error;
type Validation<A, C> = Result<ControlFlow<()>, ModelSourceError<A, ContentError, Infallible, C>>;
type Validated<'source, A, C> = Result<
    ControlFlow<(), Option<CheckedNativeFact<'source>>>,
    ModelSourceError<A, ContentError, Infallible, C>,
>;

/// Exact canonical spelling of a native value in its original stored claim.
pub(super) struct CheckedNativeFact<'source> {
    spelling: CheckedNativeSpelling<'source>,
    value: StoredNativeValue<'source>,
}

#[derive(Clone, Copy)]
pub(super) struct CheckedNativeSpelling<'source>(&'source [u8]);

type ScannedValue<'source> = (StoredNativeValue<'source>, &'source [u8]);

#[derive(Clone, Copy)]
enum Shape {
    Return,
    Reference,
    CallTargets,
    SwitchTargets,
    Body,
}

const PREFIXES: [(&[u8], Shape); 5] = [
    (b"{\"behavior\":", Shape::Return),
    (b"{\"assertion\":{\"membership\":", Shape::Reference),
    (
        b"{\"kind\":\"call_targets\",\"targets\":{\"extent\":",
        Shape::CallTargets,
    ),
    (
        b"{\"kind\":\"switch_targets\",\"targets\":{\"extent\":",
        Shape::SwitchTargets,
    ),
    (b"{\"body\":{\"ranges\":[", Shape::Body),
];
const COMMENT_PREFIX: &[u8] = b"{\"kind\":\"comment\",\"text\":\"";

fn check_fact_entry<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
) -> Validation<A::Error, C> {
    document
        .check_model_entry::<FactValue, Infallible>(offset)
        .map_err(|error| error.map_domain(ContentError::stored_value))
}

/// Validates a complete native value when its canonical spelling proves its model.
/// Other spellings need the original typed validator at the same occurrence.
/// The field guard belongs to this document and already covers the return value.
pub(super) fn validate<'source, 'resources, A, C>(
    document: &SourceDocument<'source, '_, 'resources, A, C>,
    position: SourcePosition,
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> Validated<'source, A::Error, C>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let offset = position.value();
    if projection_checkpoint()
        .map_err(ModelProjectionError::<ContentError>::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let source = document.tail_at(offset);
    if let Some(text) = source.strip_prefix(COMMENT_PREFIX) {
        return validate_plain_comment(document, position, text, frame);
    }
    let Some((shape, remaining)) = PREFIXES.iter().find_map(|(prefix, shape)| {
        source
            .strip_prefix(*prefix)
            .map(|remaining| (*shape, remaining))
    }) else {
        return Ok(ControlFlow::Continue(None));
    };
    let memory = document.memory;
    if check_fact_entry(document, offset)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let supported = memory.admission().local_source_checkpoint();
    if projection_checkpoint()
        .map_err(ModelProjectionError::<ContentError>::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let Some(supported) = supported else {
        return Ok(ControlFlow::Continue(None));
    };
    supported.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission { offset, source },
    })?;
    let mut failure = None;
    let mut check = || {
        let checked = (|| {
            if check_fact_entry(document, offset)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            checkpoint(document, offset).map_err(|source| ModelSourceError::Source { source })
        })();
        match checked {
            Ok(flow) => flow,
            Err(source) => {
                failure = Some(source);
                ControlFlow::Break(())
            }
        }
    };
    // The scanner carries one original authority outcome. An interrupted sequence
    // hands that outcome back directly, without wrapping it in each scanner reply.
    let bytes = validation_workspace::<A, C>(shape, size_of_val(&check))
        .map_err(ModelProjectionError::<ContentError>::from)?;
    let admitted = frame.grow(bytes);
    let acquired = admitted.is_ok();
    let result = (|| {
        if projection_checkpoint()
            .map_err(ModelProjectionError::<ContentError>::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission { offset, source },
        })?;
        if check().is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let remaining_position = SourcePosition::new(document.bytes.len() - remaining.len());
        let (value, tail) = match scan(shape, remaining, remaining_position, &mut check) {
            ControlFlow::Continue(Some(proved)) => proved,
            ControlFlow::Continue(None) => return Ok(ControlFlow::Continue(None)),
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        };
        if check().is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(Some(CheckedNativeFact {
            spelling: CheckedNativeSpelling(super::before_tail(document.tail_at(offset), tail)),
            value,
        })))
    })();
    let result = failure.map_or(result, Err);
    if acquired {
        let released = frame.shrink(bytes);
        debug_assert!(released);
    }
    result
}

fn validation_workspace<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    shape: Shape,
    check_bytes: usize,
) -> Result<u64, precision_wire_model::ProjectionError> {
    let reply_bytes = size_of::<Validated<'_, A::Error, C>>();
    // The terminal fault slot is vacant until a checkpoint fails. The
    // visitor then returns immediately and delivers that same typed cause.
    let entry_reply = size_of::<
        Result<
            ControlFlow<()>,
            ModelSourceError<A::Error, <FactValue as SourceModel>::Error, Infallible, C>,
        >,
    >();
    let caller_reply = size_of::<Result<(), C>>()
        + size_of::<Result<ControlFlow<()>, ModelProjectionError<Infallible>>>();
    let failure_reply =
        size_of::<Option<ModelSourceError<A::Error, ContentError, Infallible, C>>>();
    let authority_bytes = entry_reply
        .max(caller_reply)
        .max(checkpoint_reply_bytes::<A, C>())
        .max(size_of::<Validation<A::Error, C>>())
        .max(failure_reply);
    // The enclosing field reply is still empty during this synchronous call.
    // It covers the scanner's one reply, then carries its selected result back.
    let finishing = authority_bytes + size_of::<ScannedValue<'_>>();
    let scan_bytes = scan_workspace(shape, authority_bytes)
        .max(finishing)
        .saturating_sub(reply_bytes);
    checked_workspace_size(
        scan_bytes as u64,
        &[
            size_of::<(
                Shape,
                SourcePosition,
                &[u8],
                &mut MemoryReservation<'_, '_, A>,
            )>(),
            check_bytes,
        ],
    )
}

fn validate_plain_comment<'source, 'resources, A, C>(
    document: &SourceDocument<'source, '_, 'resources, A, C>,
    position: SourcePosition,
    text: &'source [u8],
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> Validated<'source, A::Error, C>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    type Scan<'source> = Result<ControlFlow<(), Option<CheckedNativeFact<'source>>>, ContentError>;
    let projection = |source: ProjectionError| ContentError::Projection(source.into());
    let text_position = SourcePosition::new(position.value() + COMMENT_PREFIX.len() - 1);
    let before_scan = size_of::<Validated<'source, A::Error, C>>()
        + size_of::<(
            &SourceDocument<'_, '_, '_, A, C>,
            &[u8],
            SourcePosition,
            &SourceContext<'_>,
        )>()
        + size_of::<Result<u64, ProjectionError>>();
    document.with_proved_member::<ClaimContent, _>(position, frame, before_scan, |context| {
        let read = || -> Scan<'source> {
            let ControlFlow::Continue(scanned) = scan_plain_comment(context, text, text_position)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            Ok(ControlFlow::Continue(scanned.map(|(value, tail)| {
                CheckedNativeFact {
                    spelling: CheckedNativeSpelling(super::before_tail(
                        document.tail_at(position.value()),
                        tail,
                    )),
                    value,
                }
            })))
        };
        let bytes = checked_workspace_size(
            0,
            &[
                size_of_val(&read),
                size_of::<Option<Scan<'_>>>(),
                size_of::<bool>(),
                size_of::<
                    Result<
                        ControlFlow<(), ControlFlow<(), Option<CheckedNativeFact<'_>>>>,
                        ContentError,
                    >,
                >(),
                size_of::<(&SourceContext<'_>, &[u8], SourcePosition, usize)>(),
                size_of::<std::slice::Chunks<'_, u8>>(),
                size_of::<std::iter::Copied<std::slice::Iter<'_, u8>>>(),
                size_of::<Result<&str, std::str::Utf8Error>>(),
                size_of::<Result<ControlFlow<(), Option<ScannedValue<'_>>>, ContentError>>(),
            ],
        )
        .map_err(projection)?;
        // The provider may distinguish source scratch from live memory.
        // Keep its independent synchronous grant through the scanner's typed reply.
        let scanned = context.with_local_scratch(bytes, read, projection)?;
        Ok(scanned.continue_value().unwrap_or(ControlFlow::Break(())))
    })
}

#[expect(clippy::expect_used, reason = "the scanned bytes are validated ASCII")]
#[expect(
    clippy::indexing_slicing,
    reason = "every length counts bytes already read from the text"
)]
fn scan_plain_comment<'source>(
    context: &SourceContext<'_>,
    text: &'source [u8],
    position: SourcePosition,
) -> Result<ControlFlow<(), Option<ScannedValue<'source>>>, ContentError> {
    const CHECKPOINT_BYTES: usize = 1024;
    let candidate = &text[..text.len().min(CommentKind::MAX_BYTES + 1)];
    let mut length = 0;
    for chunk in candidate.chunks(CHECKPOINT_BYTES) {
        let observation = SourcePosition::new(position.value() + 1 + length);
        if context
            .checkpoint_at(observation)
            .map_err(|source| ContentError::Projection(source.into()))?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        for byte in chunk.iter().copied() {
            if byte == b'"' {
                let tail = text[length..].strip_prefix(b"\"}");
                if let Some(tail) = tail
                    && length != 0
                {
                    let value =
                        std::str::from_utf8(&text[..length]).expect("validated ASCII comment");
                    return Ok(ControlFlow::Continue(Some((
                        StoredNativeValue::PlainComment(position, value),
                        tail,
                    ))));
                }
                return Ok(ControlFlow::Continue(None));
            }
            if byte == b'\\' || !(byte.is_ascii_graphic() || byte == b' ') {
                return Ok(ControlFlow::Continue(None));
            }
            length += 1;
        }
    }
    Ok(ControlFlow::Continue(None))
}

fn scan_workspace(shape: Shape, authority: usize) -> usize {
    let reply = size_of::<ControlFlow<(), Option<ScannedValue<'_>>>>();
    let address = size_of::<(StageAddress, ImageStage, u64, &[u8], &[u8])>();
    let range = size_of::<(StageAddress, ImageStage, u64, u64, &[u8], &[u8])>();
    match shape {
        Shape::Return => authority.max(reply + size_of::<Option<(ReturnBehavior, &[u8])>>()),
        Shape::Reference => {
            authority.max(reply + address + size_of::<(Membership, CrossReferenceKind)>())
        }
        Shape::CallTargets | Shape::SwitchTargets => {
            sequence_workspace::<StageAddress>(authority, reply, address)
        }
        Shape::Body => sequence_workspace::<StageRange>(authority, reply, range),
    }
}

fn sequence_workspace<Item>(authority: usize, reply: usize, decoder: usize) -> usize {
    let cursor = size_of::<(Option<Item>, SourcePosition, u64, &[u8], &[u8])>()
        + 2 * size_of::<fn(&[u8]) -> Option<(Item, &[u8])>>()
        + size_of::<(fn(Item, Item) -> bool, &mut (), bool)>();
    let read = decoder + size_of::<Option<(Item, &[u8])>>();
    let finish = reply + size_of::<Option<(StoredNativeSequence<'_, Item>, &[u8])>>();
    cursor + authority.max(read).max(finish)
}

impl<'source> CheckedNativeFact<'source> {
    pub(super) const fn spelling(&self) -> CheckedNativeSpelling<'source> {
        self.spelling
    }

    pub(super) fn value_at(
        &self,
        source: &[u8],
        position: SourcePosition,
    ) -> Option<&StoredNativeValue<'source>> {
        self.spelling
            .covers(source, position)
            .then_some(&self.value)
    }
}

impl<'source> CheckedNativeSpelling<'source> {
    pub(super) fn covers(self, source: &[u8], position: SourcePosition) -> bool {
        self.at(source, position).is_some()
    }

    pub(super) fn at(self, source: &[u8], position: SourcePosition) -> Option<&'source [u8]> {
        source
            .get(position.value()..)
            .and_then(|source| source.get(..self.0.len()))
            .filter(|source| std::ptr::eq(*source, self.0))
            .map(|_| self.0)
    }

    /// Re-emits the proven spelling after Claim semantics and identity have been checked.
    pub(super) fn emit<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        self,
        document: &SourceDocument<'_, '_, '_, A, C>,
        position: SourcePosition,
        sink: &mut dyn EmissionSink,
    ) -> Result<Projection, StoredRootError<A::Error, ContentError, C>> {
        emit_checked_bytes(self.0, document, position, sink)
    }
}

pub(super) fn emit_checked_bytes<
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    C: Error + 'static,
>(
    spelling: &[u8],
    document: &SourceDocument<'_, '_, '_, A, C>,
    position: SourcePosition,
    sink: &mut dyn EmissionSink,
) -> Result<Projection, StoredRootError<A::Error, Domain, C>> {
    emit_checked_bytes_with::<A, Domain, C, false>(
        spelling,
        document,
        position,
        sink,
        (document.memory.empty_reservation(), 0),
    )
}

/// Continues with the original proved spelling, sink and guard already admitted.
pub(super) fn emit_admitted_bytes<
    'resources,
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    C: Error + 'static,
>(
    spelling: &[u8],
    document: &SourceDocument<'_, '_, 'resources, A, C>,
    position: SourcePosition,
    sink: &mut dyn EmissionSink,
    credit: (MemoryReservation<'_, 'resources, A>, u64),
) -> Result<Projection, StoredRootError<A::Error, Domain, C>> {
    emit_checked_bytes_with::<A, Domain, C, true>(spelling, document, position, sink, credit)
}

fn emit_checked_bytes_with<
    'resources,
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    C: Error + 'static,
    const ADMITTED: bool,
>(
    spelling: &[u8],
    document: &SourceDocument<'_, '_, 'resources, A, C>,
    position: SourcePosition,
    sink: &mut dyn EmissionSink,
    (mut frame, vacant): (MemoryReservation<'_, 'resources, A>, u64),
) -> Result<Projection, StoredRootError<A::Error, Domain, C>> {
    // A large assertion stays interruptible while its proven bytes are emitted.
    const EMISSION_CHECKPOINT_BYTES: usize = 1024;
    let reply = size_of::<Result<Projection, StoredRootError<A::Error, Domain, C>>>();
    let callback = size_of::<Result<(), C>>();
    let admission = size_of::<Option<Result<(), A::Error>>>();
    let sink_reply = size_of::<Result<(), EmissionError>>();
    let guard_reply = size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    // The original result and its guard coexist until the guard is resolved.
    // The selected cause moves into the return slot only after that decision.
    let checking = checked_workspace_size(
        guard_reply as u64,
        &[callback.max(admission).max(sink_reply)],
    )
    .map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::from(source),
    })?;
    let resident = if ADMITTED {
        0
    } else {
        size_of::<&[u8]>()
            + size_of::<MemoryReservation<'_, '_, A>>()
            + size_of::<&mut dyn EmissionSink>()
    };
    let bytes = checked_workspace_size(
        checking.max(reply as u64),
        &[resident, size_of::<std::slice::Chunks<'_, u8>>()],
    )
    .map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::from(source),
    })?;
    let admitted = frame.grow(bytes.saturating_sub(vacant));
    if projection_checkpoint()
        .map_err(CheckedEmissionError::Projection)
        .map_err(|source| StoredRootError::CheckedEmission { source })?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    admitted.map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::Admission {
            offset: position.value(),
            source,
        },
    })?;
    let checked = |source| StoredRootError::CheckedEmission { source };
    for part in spelling.chunks(EMISSION_CHECKPOINT_BYTES) {
        let checkpoint = document.checkpoint.map_or(Ok(()), |check| check());
        if projection_checkpoint()
            .map_err(|source| checked(CheckedEmissionError::Projection(source)))?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        checkpoint.map_err(|source| checked(CheckedEmissionError::Checkpoint(source)))?;
        let admitted = document.memory.admission().local_source_checkpoint();
        if projection_checkpoint()
            .map_err(|source| checked(CheckedEmissionError::Projection(source)))?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        admitted
            .transpose()
            .map_err(|source| checked(CheckedEmissionError::Admission(source)))?;
        let emitted = sink.accept(part);
        if projection_checkpoint()
            .map_err(|source| checked(CheckedEmissionError::Projection(source)))?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        emitted.map_err(|source| match source {
            EmissionError::Mismatch => StoredRootError::NotCanonical,
            source => checked(CheckedEmissionError::Emission(source)),
        })?;
    }
    Ok(Projection::Completed)
}

fn scan<'source>(
    shape: Shape,
    remaining: &'source [u8],
    position: SourcePosition,
    checkpoint: &mut impl FnMut() -> ControlFlow<()>,
) -> ControlFlow<(), Option<ScannedValue<'source>>> {
    let value = match shape {
        Shape::Return => read_return(remaining),
        Shape::Reference => read_reference(remaining),
        Shape::CallTargets | Shape::SwitchTargets => {
            let Some((extent, members)) = word(
                remaining,
                [SetExtent::Open, SetExtent::Closed],
                SetExtent::name,
            )
            .and_then(|(extent, rest)| Some((extent, rest.strip_prefix(b",\"members\":[")?))) else {
                return ControlFlow::Continue(None);
            };
            let members_position =
                SourcePosition::new(position.value() + (remaining.len() - members.len()));
            let ControlFlow::Continue(members) = list(
                members,
                members_position,
                true,
                read_stage_address,
                read_target_member,
                |a, b| a < b,
                checkpoint,
            ) else {
                return ControlFlow::Break(());
            };
            members.and_then(|(members, rest)| {
                let value = match shape {
                    Shape::CallTargets => StoredNativeValue::CallTargets(extent, members),
                    _ => StoredNativeValue::SwitchTargets(extent, members),
                };
                Some((value, rest.strip_prefix(b"}}")?))
            })
        }
        Shape::Body => {
            let ControlFlow::Continue(ranges) = list(
                remaining,
                position,
                false,
                read_range,
                read_body_member,
                |a, b| a.stage() == b.stage() && a.end_exclusive() < b.start().get(),
                checkpoint,
            ) else {
                return ControlFlow::Break(());
            };
            ranges.and_then(|(ranges, rest)| {
                Some((
                    StoredNativeValue::Body(ranges),
                    rest.strip_prefix(b"},\"kind\":\"function_boundaries\"}")?,
                ))
            })
        }
    };
    ControlFlow::Continue(value)
}

fn word<T: Copy, const N: usize>(
    bytes: &[u8],
    values: [T; N],
    name: fn(T) -> &'static str,
) -> Option<(T, &[u8])> {
    let bytes = bytes.strip_prefix(b"\"")?;
    values.into_iter().find_map(|value| {
        let rest = bytes
            .strip_prefix(name(value).as_bytes())?
            .strip_prefix(b"\"")?;
        Some((value, rest))
    })
}

fn read_return(bytes: &[u8]) -> Option<ScannedValue<'_>> {
    let (behavior, rest) = word(
        bytes,
        [ReturnBehavior::Returns, ReturnBehavior::DoesNotReturn],
        ReturnBehavior::name,
    )?;
    Some((
        StoredNativeValue::Return(behavior),
        rest.strip_prefix(b",\"kind\":\"no_return\"}")?,
    ))
}

fn read_reference(bytes: &[u8]) -> Option<ScannedValue<'_>> {
    let (membership, rest) = word(
        bytes,
        [Membership::Included, Membership::Excluded],
        Membership::name,
    )?;
    let (kind, rest) = word(
        rest.strip_prefix(b",\"reference\":{\"kind\":")?,
        CrossReferenceKind::ALL,
        CrossReferenceKind::name,
    )?;
    let (target, rest) = read_stage_address(rest.strip_prefix(b",\"target\":")?)?;
    let tail = rest.strip_prefix(b"}},\"kind\":\"cross_references\"}")?;
    let reference = CrossReference::builder().kind(kind).target(target).build();
    let assertion = ReferenceAssertion::builder()
        .membership(membership)
        .reference(reference)
        .build();
    Some((StoredNativeValue::Reference(assertion), tail))
}

fn read_range(bytes: &[u8]) -> Option<(StageRange, &[u8])> {
    let (length, rest) = read_canonical_decimal(bytes.strip_prefix(b"{\"range\":{\"length\":\"")?)?;
    let (start, rest) = read_canonical_decimal(rest.strip_prefix(b"\",\"start\":\"")?)?;
    let (stage, rest) = read_stage(rest.strip_prefix(b"\"},\"stage\":\"")?)?;
    let rest = rest.strip_prefix(b"\"}")?;
    let start = match stage {
        ImageStage::FileImage => StageAddress::FileImage(FileOffset::new(start)),
        ImageStage::RuntimeImage => StageAddress::RuntimeImage(VirtualAddress::new(start)),
    };
    if length == 0 {
        return None;
    }
    Some((StageRange::new(start, length).ok()?, rest))
}

/// Reads one item from the head of the text and returns what follows it.
type ItemReader<Item> = fn(&[u8]) -> Option<(Item, &[u8])>;

/// A list with the text that follows it, when its spelling proves it; a break is a checkpoint stop.
type ListRead<'source, Item> =
    ControlFlow<(), Option<(StoredNativeSequence<'source, Item>, &'source [u8])>>;

fn list<'source, Item: Copy>(
    source: &'source [u8],
    position: SourcePosition,
    allow_empty: bool,
    read: ItemReader<Item>,
    replay: ItemReader<Item>,
    ordered: fn(Item, Item) -> bool,
    checkpoint: &mut impl FnMut() -> ControlFlow<()>,
) -> ListRead<'source, Item> {
    if let Some(tail) = source.strip_prefix(b"]") {
        return ControlFlow::Continue(allow_empty.then(|| {
            (
                StoredNativeSequence::new(source.split_at(0).0, position, 0, replay),
                tail,
            )
        }));
    }
    let mut bytes = source;
    let mut previous = None;
    let mut count = 0;
    loop {
        if checkpoint().is_break() {
            return ControlFlow::Break(());
        }
        let Some((item, tail)) = read(bytes) else {
            return ControlFlow::Continue(None);
        };
        if previous.is_some_and(|previous| !ordered(previous, item)) {
            return ControlFlow::Continue(None);
        }
        count += 1;
        if let Some(rest) = tail.strip_prefix(b"]") {
            let members = super::before_tail(source, tail);
            return ControlFlow::Continue(Some((
                StoredNativeSequence::new(members, position, count, replay),
                rest,
            )));
        }
        let Some(next) = tail.strip_prefix(b",") else {
            return ControlFlow::Continue(None);
        };
        bytes = next;
        previous = Some(item);
    }
}

fn read_target_member(bytes: &[u8]) -> Option<(StageAddress, &[u8])> {
    let (value, tail) = read_stage_address(bytes)?;
    Some((value, member_tail(tail)?))
}

fn read_body_member(bytes: &[u8]) -> Option<(StageRange, &[u8])> {
    let (value, tail) = read_range(bytes)?;
    Some((value, member_tail(tail)?))
}

fn member_tail(tail: &[u8]) -> Option<&[u8]> {
    if tail.is_empty() {
        Some(tail)
    } else {
        tail.strip_prefix(b",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{SourceDocument, encode_identity, encode_record};
    use precision_claims::{FunctionBody, SetAssertion};
    use precision_resource_bounds::{
        BoundDeclarations, BoundRole, ResourceBound, ResourceBoundError, ResourceBounds,
        RootResourceScope, ScopedMemory,
    };
    use precision_wire_model::SourcePosition;
    use std::{cell::Cell, collections::BTreeSet, io};

    const VALIDATION_OUTPUT_BYTES: u64 =
        size_of::<Validated<'_, ResourceBoundError, io::Error>>() as u64;

    #[test]
    fn plain_comment_proof_retains_the_original_spelling_and_defers_escaped_text() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let mut output = memory.reserve(VALIDATION_OUTPUT_BYTES).unwrap();
        let retained = memory.retained_bytes();
        let position = SourcePosition::new(0);
        for (bytes, plain) in [
            (
                br#"{"kind":"comment","text":"review note"}"#.as_slice(),
                Some("review note"),
            ),
            (
                br#"{"kind":"comment","text":"line\nline"}"#.as_slice(),
                None,
            ),
            (br#"{"kind":"comment","text":""}"#.as_slice(), None),
            (
                br#"{"kind":"comment","text":"review note","extra":false}"#.as_slice(),
                None,
            ),
        ] {
            let document = SourceDocument::parse(bytes, &memory).unwrap();
            let ControlFlow::Continue(proof) = validate(&document, position, &mut output).unwrap()
            else {
                panic!("the original source did not stop")
            };
            match (proof, plain) {
                (Some(proof), Some(expected)) => {
                    assert!(std::ptr::eq(
                        proof.spelling.at(bytes, position).unwrap(),
                        bytes
                    ));
                    assert!(matches!(proof.value,
                        StoredNativeValue::PlainComment(text_position, actual)
                        if actual == expected && text_position.value() == COMMENT_PREFIX.len() - 1));
                }
                (None, None) => {}
                _ => panic!("unexpected proof for the original source"),
            }
            assert_eq!(memory.retained_bytes(), retained);
        }
    }

    fn proves(bytes: &[u8]) -> bool {
        let Some((shape, remaining)) = PREFIXES.iter().find_map(|(prefix, shape)| {
            bytes
                .strip_prefix(*prefix)
                .map(|remaining| (*shape, remaining))
        }) else {
            return false;
        };
        let position = SourcePosition::new(bytes.len() - remaining.len());
        matches!(
            scan(
                shape,
                remaining,
                position,
                &mut || ControlFlow::Continue(())
            ),
            ControlFlow::Continue(Some((_, [])))
        )
    }

    #[test]
    fn native_layouts_match_the_owned_value_oracles_in_both_modes() {
        let file = StageAddress::FileImage(FileOffset::new(0));
        let runtime = StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX));
        let body = FunctionBody::new(vec![
            StageRange::new(file, 7).unwrap(),
            StageRange::new(StageAddress::FileImage(FileOffset::new(u64::MAX - 2)), 2).unwrap(),
        ])
        .unwrap();
        let mut values = vec![
            FactValue::NoReturn {
                behavior: ReturnBehavior::Returns,
            },
            FactValue::NoReturn {
                behavior: ReturnBehavior::DoesNotReturn,
            },
            FactValue::CallTargets {
                targets: SetAssertion::builder()
                    .members([file, runtime].into_iter().collect())
                    .extent(SetExtent::Closed)
                    .build(),
            },
            FactValue::SwitchTargets {
                targets: SetAssertion::builder()
                    .members(BTreeSet::default())
                    .extent(SetExtent::Open)
                    .build(),
            },
            FactValue::FunctionBoundaries { body },
        ];
        for kind in CrossReferenceKind::ALL {
            for membership in [Membership::Included, Membership::Excluded] {
                let reference = CrossReference::builder().target(runtime).kind(kind).build();
                values.push(FactValue::CrossReferences {
                    assertion: ReferenceAssertion::builder()
                        .reference(reference)
                        .membership(membership)
                        .build(),
                });
            }
        }
        for value in values {
            let record = encode_record(&value).unwrap();
            let identity = encode_identity(&value).unwrap();
            assert_eq!(record, identity);
            assert!(proves(&record), "{}", String::from_utf8_lossy(&record));
        }
    }

    #[test]
    fn native_proof_refuses_forms_that_require_normalization_or_typed_diagnostics() {
        for bytes in [
            br#"{"behavior":"returns","kind":"no_return","unknown":false}"#.as_slice(),
            br#"{"behavior":"ret\u0075rns","kind":"no_return"}"#,
            br#"{"kind":"call_targets","targets":{"extent":"open","members":[{"address":"7","stage":"file_image"},{"address":"7","stage":"file_image"}]}}"#,
            br#"{"kind":"call_targets","targets":{"extent":"open","members":[{"address":"7","stage":"file_image"},{"address":"2","stage":"file_image"}]}}"#,
            br#"{"body":{"ranges":[{"range":{"length":"1","start":"0"},"stage":"file_image"},{"range":{"length":"2","start":"1"},"stage":"file_image"}]},"kind":"function_boundaries"}"#,
            br#"{"body":{"ranges":[]},"kind":"function_boundaries"}"#,
            br#"{"body":{"ranges":[{"range":{"length":"1","start":"18446744073709551615"},"stage":"runtime_image"}]},"kind":"function_boundaries"}"#,
        ] {
            assert!(!proves(bytes), "{}", String::from_utf8_lossy(bytes));
        }
    }

    #[test]
    fn native_array_scan_honors_the_original_checkpoint_before_each_item() {
        let bytes = br#""open","members":[{"address":"2","stage":"file_image"},{"address":"7","stage":"file_image"}]}}"#;
        let mut calls = 0;
        let selected = scan(
            Shape::CallTargets,
            bytes,
            SourcePosition::new(0),
            &mut || {
                calls += 1;
                if calls == 2 {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            },
        );
        assert!(matches!(selected, ControlFlow::Break(())));
        assert_eq!(calls, 2);
    }

    #[test]
    fn native_field_keeps_the_original_refusal_without_delivering_a_proof() {
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let bounds = ResourceBounds::default();
        let (scope, _frame, scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        drop(scratch);
        let run = scope.owner().resources();
        let memory = ScopedMemory::new(&run);
        let bytes = br#"{"kind":"call_targets","targets":{"extent":"open","members":[{"address":"7","stage":"file_image"}]}}"#;
        let remaining = Cell::new(None);
        let checkpoint = || match remaining.get() {
            Some(0) => Err(io::Error::from(io::ErrorKind::Interrupted)),
            Some(count) => {
                remaining.set(Some(count - 1));
                Ok(())
            }
            None => Ok(()),
        };
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(bytes, &memory, &checkpoint).unwrap()
        else {
            panic!("the source must parse")
        };
        let mut output = memory.reserve(VALIDATION_OUTPUT_BYTES).unwrap();
        let retained = memory.retained_bytes();
        for accepted in [2, 3] {
            remaining.set(Some(accepted));
            let result = validate(&document, SourcePosition::new(0), &mut output);
            assert!(matches!(result, Err(ModelSourceError::Source {
                source: SourceError::Checkpoint { offset: 0, source },
            }) if source.kind() == io::ErrorKind::Interrupted));
            assert_eq!(memory.retained_bytes(), retained);
        }
        drop(output);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn registered_native_emission_preserves_checkpoint_and_sink_refusals() {
        struct FirstChunk<'a> {
            delivered: &'a Cell<bool>,
            refuses: bool,
        }

        impl EmissionSink for FirstChunk<'_> {
            fn accept(&mut self, _: &[u8]) -> Result<(), EmissionError> {
                assert!(
                    !self.delivered.replace(true),
                    "a refusal must stop the next chunk"
                );
                if self.refuses {
                    Err(EmissionError::Mismatch)
                } else {
                    Ok(())
                }
            }
        }

        let value = FactValue::CallTargets {
            targets: SetAssertion::builder()
                .extent(SetExtent::Closed)
                .members(
                    (0..64)
                        .map(|offset| StageAddress::RuntimeImage(VirtualAddress::new(offset)))
                        .collect(),
                )
                .build(),
        };
        let bytes = encode_record(&value).unwrap();
        let declarations: BoundDeclarations = [
            (ResourceBound::PassMemory, BoundRole::Attestation),
            (ResourceBound::PassTimeBudget, BoundRole::Attestation),
        ]
        .into_iter()
        .collect();
        let bounds = ResourceBounds::default();
        let (scope, _frame, scratch) =
            RootResourceScope::new(&bounds, &declarations, size_of::<RootResourceScope>(), 0)
                .unwrap();
        drop(scratch);
        let run = scope.owner().resources();
        let memory = ScopedMemory::new(&run);
        let sibling = memory.reserve(32).unwrap();
        for refuses in [false, true] {
            let delivered = Cell::new(false);
            let checkpoint = || {
                if delivered.get() {
                    Err(io::Error::from(io::ErrorKind::Interrupted))
                } else {
                    Ok(())
                }
            };
            let ControlFlow::Continue(document) =
                SourceDocument::parse_checked(&bytes, &memory, &checkpoint).unwrap()
            else {
                panic!("unexpected source stop")
            };
            let position = SourcePosition::new(0);
            let mut output = memory.reserve(VALIDATION_OUTPUT_BYTES).unwrap();
            let retained = memory.retained_bytes();
            let ControlFlow::Continue(Some(fact)) =
                validate(&document, position, &mut output).unwrap()
            else {
                panic!("the source must prove a canonical native fact")
            };
            let fact = fact.spelling();
            assert!(fact.covers(&bytes, position));
            assert!(!fact.covers(&bytes.clone(), position));
            assert_eq!(memory.retained_bytes(), retained);
            let result = fact.emit(
                &document,
                position,
                &mut FirstChunk {
                    delivered: &delivered,
                    refuses,
                },
            );
            if refuses {
                assert!(
                    matches!(result, Err(StoredRootError::NotCanonical)),
                    "{result:?}"
                );
            } else {
                assert!(
                    matches!(result, Err(StoredRootError::CheckedEmission {
                    source: CheckedEmissionError::Checkpoint(ref source),
                }) if source.kind() == io::ErrorKind::Interrupted),
                    "{result:?}"
                );
            }
            assert!(delivered.get(), "the compact emitter must deliver a chunk");
            assert_eq!(memory.retained_bytes(), retained);
            drop(output);
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
