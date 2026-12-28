use std::{convert::Infallible, error::Error, ops::ControlFlow, str::Utf8Error};

use precision_binary_model::{
    FileOffset, ImageStage, InputIdentity, InputIdentityParseError, SHA256_HEX_CHARS, StageAddress,
    VirtualAddress,
};
use precision_claims::{Element, ImageAnchor};
use precision_decimal_integer::MAX_SAFE_JSON_INTEGER;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_types::TypeId;
use precision_wire_model::{
    Projection, SourceModel, SourcePosition, WireValue, checked_workspace_size,
    projection_checkpoint,
};

use super::{
    CanonicalStoredMembers,
    checked_members::{emission_failure, validation_failure},
};
use crate::codec::source::ModelFlow;
use crate::codec::{
    EmissionMode, EmissionSink, ModelSourceError, SourceDocument, SourceError, StoredRootError,
};

type MemberResult<'source, T, A, C> = Result<
    ControlFlow<(), Option<CheckedLiteral<'source, T>>>,
    ModelSourceError<A, <T as SourceModel>::Error, Infallible, C>,
>;
type Compared<A, D, C> = Result<Option<Projection>, StoredRootError<A, D, C>>;
pub(super) type ReadLiteral<T> = fn(&[u8]) -> Option<(T, &[u8])>;
type SelectLiteral<T> = fn(&[u8]) -> Option<(&[u8], ReadLiteral<T>)>;
const ADDRESS_PREFIX: &[u8] = b"{\"address\":{\"address\":\"";
const TYPE_PREFIX: &[u8] = b"{\"type_id\":\"";
const ANCHOR_PREFIX: &[u8] = b"{\"input\":\"";
const MAX_DECIMAL_DIGITS: usize = 20;

pub(super) const DIGEST_SCRATCH: usize = size_of::<(&[u8; SHA256_HEX_CHARS], &[u8])>()
    + size_of::<Result<&str, Utf8Error>>()
    + size_of::<Result<InputIdentity, InputIdentityParseError>>()
    + size_of::<[u8; SHA256_HEX_CHARS / 2]>();

pub(super) const fn element_decoder_workspace_bytes() -> usize {
    decoder_workspace_bytes::<Element>() + size_of::<Option<(&[u8], ReadLiteral<Element>)>>()
}

const fn decoder_workspace_bytes<T>() -> usize {
    let decimal = decimal_workspace_bytes();
    // The address remains live through digest parsing. The typed Element
    // or Anchor is constructed only after that parser has returned.
    let decoding = (if decimal > DIGEST_SCRATCH {
        decimal
    } else {
        DIGEST_SCRATCH
    }) + size_of::<(StageAddress, ImageStage)>();
    let delivering =
        size_of::<Option<(T, &[u8])>>() + size_of::<(InputIdentity, StageAddress, ImageStage)>();
    if decoding > delivering {
        decoding
    } else {
        delivering
    }
}

pub(super) const fn decimal_workspace_bytes() -> usize {
    let scanning = size_of::<(&[u8], usize, u64, u8, u8)>()
        + size_of::<Option<&u8>>()
        + size_of::<Option<u64>>();
    let returning = size_of::<Option<(u64, &[u8])>>();
    if scanning > returning {
        scanning
    } else {
        returning
    }
}

pub(super) struct CheckedLiteral<'source, T> {
    pub(super) value: T,
    pub(super) spelling: AddressSpelling<'source>,
}

/// Canonical bytes accepted at one occurrence of the original checked source.
#[derive(Clone, Copy)]
pub(super) struct AddressSpelling<'source>(&'source [u8]);

impl<'source> AddressSpelling<'source> {
    pub(super) fn at(self, source: &[u8], position: SourcePosition) -> Option<&'source [u8]> {
        let candidate = source.get(position.value()..)?.get(..self.0.len())?;
        std::ptr::eq(self.0, candidate).then_some(self.0)
    }
}

/// Selects an exact canonical address or type subject from the checked declaration.
pub(super) fn checked_element<'source, A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'source, '_, '_, A, C>,
    position: SourcePosition,
) -> MemberResult<'source, Element, A::Error, C> {
    checked_member(document, position, select_element, 0)
}

/// Detects the original Element while its admitted field reply is vacant.
pub(super) fn checked_element_in<'source, A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'source, '_, '_, A, C>,
    position: SourcePosition,
    (reply, vacant): (&MemoryReservation<'_, '_, A>, usize),
) -> MemberResult<'source, Element, A::Error, C> {
    let available = if std::ptr::eq(document.memory, reply.workspace())
        && document
            .memory
            .admission()
            .live_memory_admission_is_passive()
        && (vacant as u64) <= reply.retained_bytes()
    {
        vacant
    } else {
        0
    };
    checked_member(document, position, select_element, available)
}

/// Selects an exact canonical image anchor from the checked declaration.
pub(super) fn checked_anchor<'source, A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'source, '_, '_, A, C>,
    position: SourcePosition,
) -> MemberResult<'source, Option<ImageAnchor>, A::Error, C> {
    checked_member(document, position, select_anchor, 0)
}

/// Checks a complete stored Element in either canonical emission mode.
///
/// A negative result leaves source and canonicality diagnostics to the full model.
///
/// # Errors
/// Original checkpoint or cumulative admission refusal.
#[doc(hidden)]
pub fn is_canonical_stored_element<A: ResourceAdmission + ?Sized>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let Some((payload, read)) = select_element(bytes) else {
        return Ok(ControlFlow::Continue(false));
    };
    let bytes_needed = checked_workspace_size(
        element_decoder_workspace_bytes() as u64,
        &[
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>>>(),
            size_of::<&[u8]>(),
        ],
    )
    .map_err(SourceError::from)?;
    let frame = memory.reserve(bytes_needed);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _frame = frame.map_err(|source| SourceError::Admission { offset: 0, source })?;
    let canonical = read(payload).is_some_and(|(_, tail)| tail.is_empty());
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(canonical))
}

fn checked_member<'source, T, A, C>(
    document: &SourceDocument<'source, '_, '_, A, C>,
    position: SourcePosition,
    select: SelectLiteral<T>,
    vacant_reply: usize,
) -> MemberResult<'source, T, A::Error, C>
where
    T: SourceModel,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let offset = position.value();
    let model_source = |source| ModelSourceError::Source { source };
    if projection_checkpoint()
        .map_err(SourceError::from)
        .map_err(model_source)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let Some(source) = document.bytes.get(offset..) else {
        return Ok(ControlFlow::Continue(None));
    };
    let Some((payload, read)) = select(source) else {
        return Ok(ControlFlow::Continue(None));
    };
    let decoder_input = size_of::<(&[u8], &[u8], ReadLiteral<T>)>();
    let decoding = decoder_workspace_bytes::<T>() + decoder_input;
    let checked = size_of::<CheckedLiteral<'_, T>>();
    let handoff = size_of::<Option<(T, &[u8])>>() + decoder_input + checked;
    let checking = checked
        + member_authority_bytes::<T, A, C>().max(size_of::<MemberResult<'_, T, A::Error, C>>());
    let setup = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>()
        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>()
        + decoder_input;
    let phase = decoding.max(handoff).max(checking).max(setup);
    let working = phase.saturating_sub(vacant_reply);
    let bytes = checked_workspace_size(
        0,
        &[
            working,
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<(&SourceDocument<'_, '_, '_, A, C>, usize)>(),
            if vacant_reply == 0 {
                0
            } else {
                size_of::<usize>()
            },
        ],
    )
    .map_err(SourceError::from)
    .map_err(model_source)?;
    let frame = document.memory.reserve(bytes);
    if projection_checkpoint()
        .map_err(SourceError::from)
        .map_err(model_source)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = frame.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission { offset, source },
    })?;
    let decoded = read(payload);
    if projection_checkpoint()
        .map_err(SourceError::from)
        .map_err(model_source)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let Some((value, tail)) = decoded else {
        return Ok(ControlFlow::Continue(None));
    };
    // The typed return slot is live only after decimal and digest parsing finish.
    let checked = CheckedLiteral {
        value,
        spelling: AddressSpelling(super::before_tail(source, tail)),
    };
    let released = frame.shrink((working - checking.saturating_sub(vacant_reply)) as u64);
    debug_assert!(released);
    if check_member_authority::<T, A, C>(document, offset)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(Some(checked)))
}

pub(super) const fn member_authority_bytes<T, A, C>() -> usize
where
    T: SourceModel,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let entry =
        size_of::<Result<ControlFlow<()>, ModelSourceError<A::Error, T::Error, Infallible, C>>>();
    let fallback = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>();
    let checkpoint = size_of::<Option<Result<(), A::Error>>>()
        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    let local = if fallback > checkpoint {
        fallback
    } else {
        checkpoint
    };
    if entry > local { entry } else { local }
}

pub(super) fn check_member_authority<T, A, C>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
) -> ModelFlow<(), A::Error, T::Error, Infallible, C>
where
    T: SourceModel,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    if document
        .check_model_entry::<T, Infallible>(offset)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    // The callback can stop the original run even when it returns success.
    let memory = document.memory;
    let model_source = |source| ModelSourceError::Source { source };
    let admitted = memory
        .admission()
        .local_source_checkpoint()
        .unwrap_or_else(|| memory.reserve(0).map(drop));
    if projection_checkpoint()
        .map_err(SourceError::from)
        .map_err(model_source)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| model_source(SourceError::Admission { offset, source }))?;
    Ok(ControlFlow::Continue(()))
}

/// Reuses the spelling established during field validation on the same source.
/// The typed value supplies canonical emission when its spelling was unproven or normalized.
pub(super) fn emit_validated_address<T, A, Domain, C, const N: usize>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, N, C>,
    index: usize,
    value: &T,
    spelling: Option<AddressSpelling<'_>>,
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
    map_domain: fn(T::Error) -> Domain,
) -> Compared<A::Error, Domain, C>
where
    T: SourceModel + WireValue,
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
    C: Error + 'static,
{
    let Some(position) = members.positions.get(index) else {
        return Ok(None);
    };
    let Some(spelling) = spelling.and_then(|proof| proof.at(members.document.bytes, position))
    else {
        return members.emit_validated_field(index, value, mode, sink, map_domain);
    };
    let replay_failure =
        |source: precision_wire_model::ProjectionError| StoredRootError::ReplaySource {
            source: source.into(),
        };
    if projection_checkpoint().map_err(replay_failure)?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    let bytes = const {
        checked_workspace_size(
            0,
            &[
                size_of::<MemoryReservation<'_, '_, A>>(),
                member_authority_bytes::<T, A, C>(),
                size_of::<Compared<A::Error, Domain, C>>(),
                size_of::<(&SourceDocument<'_, '_, '_, A, C>, &mut dyn EmissionSink)>(),
                size_of::<(SourcePosition, &[u8], fn(T::Error) -> Domain)>(),
            ],
        )
    }
    .map_err(replay_failure)?;
    let frame = members.memory().reserve(bytes);
    if projection_checkpoint().map_err(replay_failure)?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    let _frame = frame.map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::Admission {
            offset: position.value(),
            source,
        },
    })?;
    if check_member_authority::<T, A, C>(members.document, position.value())
        .map_err(|error| validation_failure(error.map_domain(map_domain)))?
        .is_break()
    {
        return Ok(Some(Projection::Stopped));
    }
    let emitted = sink.accept(spelling);
    if projection_checkpoint().map_err(replay_failure)?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    emitted.map_err(emission_failure)?;
    Ok(Some(Projection::Completed))
}

fn select_element(source: &[u8]) -> Option<(&[u8], ReadLiteral<Element>)> {
    if let Some(bytes) = source.strip_prefix(ADDRESS_PREFIX) {
        Some((bytes, read_address))
    } else {
        Some((source.strip_prefix(TYPE_PREFIX)?, read_type))
    }
}

pub(super) fn read_element(bytes: &[u8]) -> Option<(Element, &[u8])> {
    let (value, read) = select_element(bytes)?;
    read(value)
}

/// Reconstructs an already checked literal from the same immutable source.
/// The caller admits the decoder and destination, and owns the original proof.
pub(super) fn restore_element(bytes: &[u8]) -> Option<CheckedLiteral<'_, Element>> {
    let (value, tail) = read_element(bytes)?;
    let spelling = AddressSpelling(bytes.get(..bytes.len().checked_sub(tail.len())?)?);
    Some(CheckedLiteral { value, spelling })
}

fn select_anchor(source: &[u8]) -> Option<(&[u8], ReadLiteral<Option<ImageAnchor>>)> {
    Some((source.strip_prefix(ANCHOR_PREFIX)?, read_anchor))
}

/// Reads canonical u64 digits before a delimiter, without a sign or leading zeroes.
pub(super) fn read_canonical_decimal(bytes: &[u8]) -> Option<(u64, &[u8])> {
    read_canonical_decimal_before(bytes, |byte| byte == b'"')
}

/// Borrows a complete canonical unsigned JSON number in the exact integer range.
pub(super) fn read_canonical_unsigned_number(bytes: &[u8]) -> Option<&[u8]> {
    let (_, rest) = read_canonical_unsigned_value(bytes)?;
    Some(super::before_tail(bytes, rest))
}

pub(super) fn read_canonical_unsigned_value(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let (value, rest) = read_canonical_decimal_before(bytes, |byte| {
        matches!(byte, b',' | b'}' | b']') || byte.is_ascii_whitespace()
    })?;
    (i128::from(value) <= MAX_SAFE_JSON_INTEGER).then_some((value, rest))
}

fn read_canonical_decimal_before(
    bytes: &[u8],
    delimiter: impl Fn(u8) -> bool,
) -> Option<(u64, &[u8])> {
    let first = *bytes.first()?;
    if !first.is_ascii_digit() {
        return None;
    }
    let mut value = u64::from(first - b'0');
    let mut cursor = 1;
    while cursor <= MAX_DECIMAL_DIGITS {
        let byte = *bytes.get(cursor)?;
        if delimiter(byte) {
            return Some((value, bytes.get(cursor..)?));
        }
        if first == b'0' || !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add(u64::from(byte - b'0'))?;
        cursor += 1;
    }
    None
}

fn read_address(bytes: &[u8]) -> Option<(Element, &[u8])> {
    let (address, rest) = read_stage_address_members(bytes)?;
    let (input, rest) = read_digest(rest.strip_prefix(b",\"input\":\"")?)?;
    Some((Element::new(input, address), rest.strip_prefix(b"\"}")?))
}

pub(super) fn read_stage_address(bytes: &[u8]) -> Option<(StageAddress, &[u8])> {
    read_stage_address_members(bytes.strip_prefix(b"{\"address\":\"")?)
}

fn read_stage_address_members(bytes: &[u8]) -> Option<(StageAddress, &[u8])> {
    let (address, rest) = read_canonical_decimal(bytes)?;
    let rest = rest.strip_prefix(b"\",\"stage\":\"")?;
    let (stage, rest) = read_stage(rest)?;
    let address = match stage {
        ImageStage::FileImage => StageAddress::FileImage(FileOffset::new(address)),
        ImageStage::RuntimeImage => StageAddress::RuntimeImage(VirtualAddress::new(address)),
    };
    Some((address, rest.strip_prefix(b"\"}")?))
}

fn read_type(bytes: &[u8]) -> Option<(Element, &[u8])> {
    let (digest, rest) = read_digest(bytes)?;
    Some((
        Element::Type {
            type_id: TypeId::from_digest(*digest.digest()),
        },
        rest.strip_prefix(b"\"}")?,
    ))
}

fn read_anchor(bytes: &[u8]) -> Option<(Option<ImageAnchor>, &[u8])> {
    let (input, rest) = read_digest(bytes)?;
    let (stage, rest) = read_stage(rest.strip_prefix(b"\",\"stage\":\"")?)?;
    let anchor = ImageAnchor::builder().input(input).stage(stage).build();
    Some((Some(anchor), rest.strip_prefix(b"\"}")?))
}

pub(super) fn read_stage(bytes: &[u8]) -> Option<(ImageStage, &[u8])> {
    if let Some(rest) = bytes.strip_prefix(b"file_image") {
        Some((ImageStage::FileImage, rest))
    } else {
        Some((
            ImageStage::RuntimeImage,
            bytes.strip_prefix(b"runtime_image")?,
        ))
    }
}

pub(super) fn read_digest(bytes: &[u8]) -> Option<(InputIdentity, &[u8])> {
    let (digits, rest) = bytes.split_first_chunk::<SHA256_HEX_CHARS>()?;
    Some((std::str::from_utf8(digits).ok()?.parse().ok()?, rest))
}

#[cfg(test)]
mod tests {
    use crate::codec::stored_root::StoredMemberContext;
    use std::cell::Cell;

    use precision_resource_bounds::{
        BoundDeclarations, BoundRole, ResourceBound, ResourceBounds, ResourceRunError,
        RootResourceScope, ScopedMemory,
    };

    use super::*;
    use crate::codec::CountSink;

    #[test]
    fn a_retained_value_keeps_the_original_lexer_refusal_before_emission() {
        let element = Element::Type {
            type_id: TypeId::from_digest([4; 32]),
        };
        let prefix = br#"{"element":"#;
        let mut bytes = prefix.to_vec();
        bytes.extend(crate::encode_record(&element).unwrap());
        bytes.push(b'}');
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let armed = Cell::new(false);
        let calls = Cell::new(0);
        let checkpoint = || {
            if armed.get() {
                let next = calls.get() + 1;
                calls.set(next);
                if next == 2 {
                    return Err(std::io::Error::from(std::io::ErrorKind::TimedOut));
                }
            }
            Ok(())
        };
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(&bytes, &memory, &checkpoint).unwrap()
        else {
            panic!("expected a complete stored object");
        };
        let positions = super::super::StoredPositions::<1>::from_slots(|_| {
            Some(SourcePosition::new(prefix.len()))
        });
        let members = CanonicalStoredMembers {
            document: &document,
            positions: &positions,
            context: StoredMemberContext::new(1, false),
        };
        let retained = memory.retained_bytes();
        let mut sink = CountSink::default();
        armed.set(true);
        let failure =
            members.emit_validated_field(0, &element, EmissionMode::Record, &mut sink, |source| {
                source
            });
        assert!(matches!(
            failure,
            Err(StoredRootError::ReplaySource { source: SourceError::Checkpoint { offset, source } })
                if offset == prefix.len() && source.kind() == std::io::ErrorKind::TimedOut
        ));
        assert_eq!(calls.get(), 2);
        assert_eq!(sink.count(), 0);
        assert_eq!(memory.retained_bytes(), retained);
    }

    #[test]
    fn standalone_element_proof_covers_only_the_complete_canonical_occurrence() {
        let elements = [
            Element::new(
                InputIdentity::from_digest([8; 32]),
                StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX)),
            ),
            Element::new(
                InputIdentity::from_digest([7; 32]),
                StageAddress::FileImage(FileOffset::new(0)),
            ),
            Element::Type {
                type_id: TypeId::from_digest([4; 32]),
            },
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        for element in elements {
            let mut canonical = crate::encode_record(&element).unwrap();
            assert_eq!(crate::encode_identity(&element).unwrap(), canonical);
            assert_eq!(
                is_canonical_stored_element(&canonical, &memory).unwrap(),
                ControlFlow::Continue(true)
            );
            canonical.push(b' ');
            assert_eq!(
                is_canonical_stored_element(&canonical, &memory).unwrap(),
                ControlFlow::Continue(false)
            );
            canonical.truncate(canonical.len() - 2);
            canonical.push(b' ');
            assert_eq!(
                is_canonical_stored_element(&canonical, &memory).unwrap(),
                ControlFlow::Continue(false)
            );
            assert_eq!(memory.retained_bytes(), 32);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_literals_honor_the_original_scope_after_the_model_checkpoint() {
        let element = Element::Type {
            type_id: TypeId::from_digest([4; 32]),
        };
        let anchor = ImageAnchor::builder()
            .input(InputIdentity::from_digest([3; 32]))
            .stage(ImageStage::FileImage)
            .build();
        let subject = crate::encode_record(&element).unwrap();
        let anchor = crate::encode_record(&anchor).unwrap();
        for (key, value, emitting) in [("element", subject, true), ("anchor", anchor, false)] {
            let prefix = format!(r#"{{"{key}":"#);
            let mut source = prefix.as_bytes().to_vec();
            source.extend_from_slice(&value);
            source.push(b'}');
            assert_checkpoint_refusal(&source, prefix.len(), emitting, &element);
        }
    }

    fn assert_checkpoint_refusal(source: &[u8], offset: usize, emitting: bool, element: &Element) {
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
        let armed = Cell::new(false);
        let checkpoint = || {
            if armed.replace(false) {
                assert_eq!(
                    run.stop(ResourceBound::PassTimeBudget),
                    Err(ResourceRunError::Stopped {
                        bound: ResourceBound::PassTimeBudget,
                    })
                );
            }
            Ok::<(), Infallible>(())
        };
        let ControlFlow::Continue(document) =
            SourceDocument::parse_checked(source, &memory, &checkpoint).unwrap()
        else {
            panic!("unexpected source stop")
        };
        let members = CanonicalStoredMembers {
            document: &document,
            positions: &super::super::StoredPositions::<1>::from_slots(|_| {
                Some(SourcePosition::new(offset))
            }),
            context: StoredMemberContext::new(1, false),
        };
        let spelling = if emitting {
            let ControlFlow::Continue(Some(checked)) =
                checked_element(&document, SourcePosition::new(offset)).unwrap()
            else {
                panic!("the canonical Element must establish a spelling")
            };
            assert_eq!(checked.value, *element);
            let copied = source.to_vec();
            assert!(
                checked
                    .spelling
                    .at(&copied, SourcePosition::new(offset))
                    .is_none()
            );
            assert!(
                checked
                    .spelling
                    .at(source, SourcePosition::new(offset + 1))
                    .is_none()
            );
            Some(checked.spelling)
        } else {
            None
        };
        let retained = memory.retained_bytes();
        armed.set(true);
        let mut sink = CountSink::default();
        let refusal = if emitting {
            match emit_validated_address(
                &members,
                0,
                element,
                spelling,
                EmissionMode::Record,
                &mut sink,
                |source| source,
            ) {
                Err(StoredRootError::ReplaySource { source }) => source,
                result => panic!("expected the original emission refusal, got {result:?}"),
            }
        } else {
            match checked_anchor(&document, SourcePosition::new(offset)) {
                Err(ModelSourceError::Source { source }) => source,
                _ => panic!("expected the original anchor validation refusal"),
            }
        };
        assert!(
            matches!(refusal,
                SourceError::Admission {
                    offset: actual,
                    source: ResourceRunError::Stopped { bound: ResourceBound::PassTimeBudget },
                } if actual == offset
            ),
            "{refusal:?}"
        );
        assert_eq!(sink.count(), 0);
        assert_eq!(memory.retained_bytes(), retained);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
