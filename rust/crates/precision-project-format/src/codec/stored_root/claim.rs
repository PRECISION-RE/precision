use std::ops::{ControlFlow, Range};
use std::{convert::Infallible, error::Error};

use precision_binary_model::SHA256_HEX_CHARS;
use precision_claims::{
    Claim, ClaimContent, ClaimId, ClaimStatus, Element, NameRole, StoredClaimDeclaration,
    StoredClaimIdentityInputs, StoredNativeValue,
};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{
    CharacterVisitor, ModelOperation, ModelProjectionError, ModelVisitor, Projection,
    SourceContext, SourceDiagnosticFinalizationError, SourceDiagnosticVisitor, SourceFailureClass,
    SourceModel, SourceNode, SourcePosition, WireCharacters, checked_workspace_size,
    model_projection_checkpoint, projection_checkpoint,
};

use super::StoredRootFlow;
use super::attribution::{AttributionObservation, ValidatedAttribution};
use super::checked_members::{finish_open_with_read, validation_failure};
use super::claim_content::{
    ATTRIBUTION_SLOT, CheckedDetail, CheckedName, CheckedProducer, ContentComparison,
    ContentObservation, VALUE_SLOT, ValidatedContent, validate_content_fields,
};
use super::declared_root::{DeclaredLayout, parse_declared_started};
use super::element::{DIGEST_SCRATCH, check_member_authority, member_authority_bytes, read_digest};
use super::member_literal::{
    declared_member_value, enum_text_workspace, read_enum_text, sha256_literal,
};
use super::native_fact::{CheckedNativeFact, emit_checked_bytes};
use super::positions::{
    CompactStoredPositions, FieldwisePositions, PositionSlots, StoredPositions,
};
use super::{
    CanonicalStoredMembers, CanonicalStoredRoot, CheckedStoredObjectModel, StoredMemberContext,
};
use crate::codec::source::ClaimTextPaths;
use crate::codec::source::SourceFlow;
use crate::codec::{
    CheckedSourceEvent, EmissionError, EmissionMode, EmissionSink, ModelSourceError,
    SourceDocument, SourceError, StoredRootError,
};

mod identity_text;
#[cfg(test)]
mod tests;

use identity_text::{NameIdentityText, NativeIdentityText, PlainNativeIdentityText};

struct ClaimValidation;

type ClaimSourceError = <Claim as SourceModel>::Error;
type CheckedModel<A, C> = Result<Projection, ModelSourceError<A, ClaimSourceError, Infallible, C>>;
type CheckedValue<A, C, Value> =
    Result<ControlFlow<(), Value>, ModelSourceError<A, ClaimSourceError, Infallible, C>>;
type OpenClaim<'source, 'workspace, 'resources, A, C> =
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Claim, C>;
type ClaimKeys = (ClaimId, Element);
const CLAIM_ID_SCRATCH: usize = DIGEST_SCRATCH
    + size_of::<(precision_binary_model::InputIdentity, &[u8])>()
    + size_of::<Option<(ClaimId, &[u8])>>();
const CLAIM_ID_SUFFIX_READ_BYTES: u64 =
    (CLAIM_ID_SCRATCH + size_of::<(&[u8], &[u8], usize)>() + size_of::<Option<ClaimId>>()) as u64;
const CLAIM_KEYS_SUFFIX_READ_BYTES: u64 = CLAIM_ID_SUFFIX_READ_BYTES
    + (size_of::<Option<&Element>>() + size_of::<Option<ClaimKeys>>()) as u64;
pub(super) const CLAIM_SUFFIX_PROOF_BYTES: usize =
    enum_text_workspace::<ClaimStatus>() + size_of::<(&[u8], &[u8], SourcePosition, usize)>();
type IdentityTextObservations<'proof, 'source> = (
    Option<&'proof CheckedProducer>,
    Option<&'proof ValidatedAttribution<'source>>,
    Option<&'proof CheckedName<'source>>,
    Option<SourcePosition>,
);
struct ObservedContent<'source, Positions, Text> {
    position: SourcePosition,
    positions: Positions,
    attribution: Option<ValidatedAttribution<'source>>,
    producer: Option<CheckedProducer>,
    text: Text,
}

struct NameAndDetail<'source> {
    name: Option<CheckedName<'source>>,
    detail: Option<CheckedDetail>,
}

trait ObservedNameAndDetail<'source> {
    fn name(&self) -> Option<&CheckedName<'source>>;
    fn detail(&self) -> Option<&CheckedDetail>;
}

impl<'source> ObservedNameAndDetail<'source> for NameAndDetail<'source> {
    fn name(&self) -> Option<&CheckedName<'source>> {
        self.name.as_ref()
    }

    fn detail(&self) -> Option<&CheckedDetail> {
        self.detail.as_ref()
    }
}

impl<'source> ObservedNameAndDetail<'source> for () {
    fn name(&self) -> Option<&CheckedName<'source>> {
        None
    }

    fn detail(&self) -> Option<&CheckedDetail> {
        None
    }
}

impl<'source, Positions: PositionSlots<10>, Text: ObservedNameAndDetail<'source>>
    ObservedContent<'source, Positions, Text>
{
    fn identity_texts(&self, bytes: &[u8]) -> IdentityTextObservations<'_, 'source> {
        let attribution = self.attribution.as_ref().filter(|proof| {
            self.positions
                .get(ATTRIBUTION_SLOT)
                .is_some_and(|position| proof.covers(bytes, position))
        });
        (
            self.producer.as_ref(),
            attribution,
            self.text.name(),
            self.text.detail().map(|detail| detail.position),
        )
    }
}

struct ComparedContent {
    element: Element,
    proved_root: bool,
}

/// An opened claim and the keys read along its validation, when they were asked for.
type KeyedClaim<'source, 'workspace, 'resources, A, C> = (
    OpenClaim<'source, 'workspace, 'resources, A, C>,
    Option<ClaimKeys>,
);

/// Whether a stored claim carries the sought identity, and the span of its element.
type ClaimIndex = (bool, Option<Range<usize>>);

#[repr(u8)]
#[expect(
    clippy::large_enum_variant,
    reason = "boxing a proof would allocate outside the admitted frame"
)]
enum ClaimComparison<'source, Positions> {
    Content(ContentComparison<'source, Positions>),
    Suffix(ComparedContent),
}

impl<Positions: FieldwisePositions<10> + Copy> ClaimComparison<'_, Positions> {
    fn element(&self) -> &Element {
        match self {
            Self::Content(content) => content.element(),
            Self::Suffix(content) => &content.element,
        }
    }
}

/// Selects the literal `content.element` object in one complete checked source pass.
/// The range is lexical evidence for a caller that already proved the stored Claim.
/// Other JSON layouts need the caller's general checked path.
///
/// # Errors
/// Original source, admission or checkpoint refusal.
#[doc(hidden)]
pub fn read_stored_claim_element_span_checked<A, C>(
    bytes: &[u8],
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), C>,
) -> SourceFlow<Option<Range<usize>>, A::Error, C>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    if SourceDocument::<'_, '_, '_, A, C>::start_checked_parse(checkpoint)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes_needed = checked_workspace_size(
        0,
        &[
            size_of::<ElementObservation>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<Option<SourceError<A::Error, Infallible, C>>>(),
            size_of::<Result<ControlFlow<()>, SourceError<A::Error, Infallible, C>>>(),
            size_of::<(
                &[u8],
                &ScopedMemory<'_, A>,
                &mut ElementObservation,
                &mut Option<SourceError<A::Error, Infallible, C>>,
            )>(),
            size_of::<
                Result<
                    ControlFlow<
                        (),
                        (
                            SourceDocument<'_, '_, '_, A, C>,
                            MemoryReservation<'_, '_, A>,
                        ),
                    >,
                    SourceError<A::Error, Infallible, C>,
                >,
            >(),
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
    let frame = frame.map_err(|source| SourceError::Admission { offset: 0, source })?;
    let mut observed = ElementObservation {
        in_content: false,
        seen_content: false,
        element: ElementSpan::Unseen,
    };
    let mut failure = None;
    let parsed =
        SourceDocument::parse_checked_started(bytes, memory, checkpoint, &mut |event, _| {
            match super::value::source_checkpoint(memory, event.span.start) {
                Ok(ControlFlow::Continue(())) => {
                    observed.observe(bytes, &event);
                    ControlFlow::Continue(())
                }
                Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
                Err(source) => {
                    failure = Some(source);
                    ControlFlow::Break(())
                }
            }
        });
    if let Some(source) = failure {
        return Err(source);
    }
    let completed = match parsed? {
        ControlFlow::Continue((_document, _document_frame)) => match observed.element {
            ElementSpan::Complete(span) => ControlFlow::Continue(Some(span)),
            _ => ControlFlow::Continue(None),
        },
        ControlFlow::Break(()) => ControlFlow::Break(()),
    };
    drop(frame);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(completed)
}

struct ElementObservation {
    in_content: bool,
    seen_content: bool,
    element: ElementSpan,
}

enum ElementSpan {
    Unseen,
    Pending,
    Object(usize),
    Complete(Range<usize>),
    Unsupported,
}

impl ElementObservation {
    fn observe(&mut self, bytes: &[u8], event: &CheckedSourceEvent<'_>) {
        let matches = |name: &[u8]| bytes.get(event.span.clone()) == Some(name);
        if event.depth == 1 && event.member_name {
            self.in_content = matches(b"\"content\"");
            if self.in_content && std::mem::replace(&mut self.seen_content, true) {
                self.element = ElementSpan::Unsupported;
            }
            return;
        }
        if event.depth != 2 || !self.in_content {
            return;
        }
        if event.member_name {
            if matches(b"\"element\"") {
                self.element = match self.element {
                    ElementSpan::Unseen => ElementSpan::Pending,
                    _ => ElementSpan::Unsupported,
                };
            }
            return;
        }
        match (&self.element, event.token) {
            (ElementSpan::Pending, justjson::CheckedToken::Object) => {
                self.element = ElementSpan::Object(event.span.start);
            }
            (ElementSpan::Pending, justjson::CheckedToken::Colon) => {}
            (ElementSpan::Pending, _) => self.element = ElementSpan::Unsupported,
            (ElementSpan::Object(start), justjson::CheckedToken::ObjectEnd) => {
                self.element = ElementSpan::Complete(*start..event.span.end);
            }
            _ => {}
        }
    }
}

/// Opens a canonical Claim using its original account and checkpoints.
///
/// The mandatory source pass remembers the Content member positions when its layout
/// permits independent validation of the fields.
///
/// # Errors
/// Original source, model, canonicality, admission or checkpoint refusal.
pub fn open_stored_claim_checked<'source, 'workspace, 'resources, A, C>(
    bytes: &'source [u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
) -> StoredRootFlow<OpenClaim<'source, 'workspace, 'resources, A, C>, A::Error, ClaimSourceError, C>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    if SourceDocument::<'_, '_, '_, A, C>::start_checked_parse(checkpoint)
        .map_err(|source| StoredRootError::Source { source })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    open_claim_after_start::<A, C, _, (), 0, 0>(
        bytes,
        mode,
        memory,
        checkpoint,
        (|_, _| (), |row, _| Ok(ControlFlow::Continue(row))),
    )
}

/// Opens a canonical Claim and returns keys established by independent validation of its declaration.
/// The keys belong to the returned row. Layouts using whole-model validation return no keys.
/// The caller owns the receiving row and keys through their final transfer.
///
/// # Errors
/// Original source, model, canonicality, admission or checkpoint refusal.
pub fn open_stored_claim_with_keys_checked<'source, 'workspace, 'resources, A, C>(
    bytes: &'source [u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
) -> StoredRootFlow<KeyedClaim<'source, 'workspace, 'resources, A, C>, A::Error, ClaimSourceError, C>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    if SourceDocument::<'_, '_, '_, A, C>::start_checked_parse(checkpoint)
        .map_err(|source| StoredRootError::Source { source })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let opened =
        open_claim_after_start::<A, C, _, Option<ClaimKeys>, CLAIM_KEYS_SUFFIX_READ_BYTES, 0>(
            bytes,
            mode,
            memory,
            checkpoint,
            (
                |bytes, element| Some((read_id_from_proved_suffix(bytes)?, *element?)),
                |row, keys| Ok(ControlFlow::Continue((row, keys.flatten()))),
            ),
        )?;
    if projection_checkpoint()
        .map_err(|source| StoredRootError::Source {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(opened)
}

/// Reads the ID established by the complete canonical Claim proof.
///
/// Layouts that need the whole-model path read the ID from the checked row.
///
/// # Errors
/// Original source, model, canonicality, admission or checkpoint refusal.
#[doc(hidden)]
pub fn read_stored_claim_id_checked<'workspace, A, C>(
    bytes: &[u8],
    memory: &'workspace ScopedMemory<'_, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
) -> Result<ControlFlow<(), ClaimId>, StoredRootError<A::Error, ClaimSourceError, C>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let source_error = |source| StoredRootError::Source { source };
    if SourceDocument::<'_, '_, '_, A, C>::start_checked_parse(checkpoint)
        .map_err(source_error)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    // The accepted suffix supplies the identifier after validation retires.
    let projected =
        open_claim_after_start::<A, C, _, Option<ClaimId>, CLAIM_ID_SUFFIX_READ_BYTES, 0>(
            bytes,
            EmissionMode::Record,
            memory,
            checkpoint,
            (
                |bytes, _| read_id_from_proved_suffix(bytes),
                |row, id| match id.flatten() {
                    Some(id) => Ok(ControlFlow::Continue(id)),
                    None => read_id_from_checked_row(&row),
                },
            ),
        )?;
    if projection_checkpoint()
        .map_err(|source| source_error(source.into()))?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(projected)
}

/// Validates the original Claim and reads its index coordinates before releasing the row.
///
/// # Errors
/// Original canonical proof, identifier, element replay or source refusal.
#[doc(hidden)]
pub fn read_stored_claim_index_checked<'workspace, A, C>(
    bytes: &[u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'_, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    digest: &[u8; 32],
) -> StoredRootFlow<ClaimIndex, A::Error, ClaimSourceError, C>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    read_claim_index_fields::<A, C, 0>(bytes, mode, memory, checkpoint, digest, None)
}

/// Checks the original Claim and only selects an element for its expected identifier.
///
/// # Errors
/// Original canonical proof, identifier, element replay or source refusal.
#[doc(hidden)]
pub fn read_exact_stored_claim_index_checked<'workspace, A, C>(
    bytes: &[u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'_, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    digest: &[u8; 32],
    read_element: bool,
) -> StoredRootFlow<ClaimIndex, A::Error, ClaimSourceError, C>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    read_claim_index_fields::<A, C, 0>(bytes, mode, memory, checkpoint, digest, Some(read_element))
}

/// Performs an exact reverse-index read while the backend's admitted result is vacant.
///
/// The caller lends only the bytes of its result which the backend cannot produce
/// until this callback returns. The checkpoint's own receiving slots stay separate.
///
/// # Errors
/// Original canonical proof, identifier, element replay or source refusal.
#[doc(hidden)]
pub fn read_exact_stored_claim_index_checked_in_backend_reply<
    'workspace,
    A,
    C,
    const REPLY_BYTES: u64,
>(
    bytes: &[u8],
    mode: EmissionMode,
    backend: &MemoryReservation<'workspace, '_, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    digest: &[u8; 32],
    read_element: bool,
) -> StoredRootFlow<ClaimIndex, A::Error, ClaimSourceError, C>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let memory = backend.workspace();
    let admission = memory.admission();
    if backend.retained_bytes() >= REPLY_BYTES
        && backend.has_unregistered_debit()
        && admission.live_memory_admission_is_passive()
        && admission.shares_live_and_source_admission()
        && admission.local_source_checkpoint_is_inert()
    {
        return read_claim_index_fields::<A, C, REPLY_BYTES>(
            bytes,
            mode,
            memory,
            checkpoint,
            digest,
            Some(read_element),
        );
    }
    read_exact_stored_claim_index_checked(bytes, mode, memory, checkpoint, digest, read_element)
}

fn read_claim_index_fields<'workspace, A, C, const HASH_REPLY_BYTES: u64>(
    bytes: &[u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'_, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    digest: &[u8; 32],
    exact_element: Option<bool>,
) -> StoredRootFlow<ClaimIndex, A::Error, ClaimSourceError, C>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    if SourceDocument::<'_, '_, '_, A, C>::start_checked_parse(checkpoint)
        .map_err(|source| StoredRootError::Source { source })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    open_claim_after_start::<A, C, _, (), 0, HASH_REPLY_BYTES>(
        bytes,
        mode,
        memory,
        checkpoint,
        (
            |_, _| (),
            |row, _| {
                let ControlFlow::Continue(matches) =
                    read_id_from_checked_row(&row)?.map_continue(|id| id.digest() == digest)
                else {
                    return Ok(ControlFlow::Break(()));
                };
                // Reverse Owner still replays the original identifier. A
                // mismatched identifier precedes the reverse Element replay.
                if exact_element.is_some_and(|element| !element || !matches) {
                    return Ok(ControlFlow::Continue((matches, None)));
                }
                let replay_error = |source| StoredRootError::ReplaySource { source };
                let workspace = checked_workspace_size(
                    0,
                    &[
                        size_of::<bool>(),
                        size_of::<MemoryReservation<'_, '_, A>>(),
                        size_of::<
                            Result<
                                ControlFlow<(), Option<Range<usize>>>,
                                SourceError<A::Error, Infallible, C>,
                            >,
                        >(),
                    ],
                )
                .map_err(|source| replay_error(source.into()))?;
                let frame = memory.reserve(workspace);
                if projection_checkpoint()
                    .map_err(|source| replay_error(source.into()))?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                let _frame = frame
                    .map_err(|source| replay_error(SourceError::Admission { offset: 0, source }))?;
                row.object_member_span(&["content", "element"])
                    .map_err(replay_error)
                    .map(|span| span.map_continue(|span| (matches, span)))
            },
        ),
    )
}

fn read_id_from_proved_suffix(bytes: &[u8]) -> Option<ClaimId> {
    let before_status = bytes
        .strip_suffix(br#","status":"active"}"#)
        .or_else(|| bytes.strip_suffix(br#","status":"retracted"}"#))?;
    let id_width = SHA256_HEX_CHARS + b"\"\"".len();
    let (content, id) =
        before_status.split_at_checked(before_status.len().checked_sub(id_width)?)?;
    if !content.ends_with(br#","id":"#) {
        return None;
    }
    let (id, tail) = read_claim_id_literal(id)?;
    tail.is_empty().then_some(id)
}

fn read_id_from_checked_row<A, C>(
    row: &OpenClaim<'_, '_, '_, A, C>,
) -> Result<ControlFlow<(), ClaimId>, StoredRootError<A::Error, ClaimSourceError, C>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let replay_error = |source| StoredRootError::ReplaySource { source };
    let bytes = checked_workspace_size(
        0,
        &[
            size_of::<
                Result<
                    ControlFlow<(), Option<std::ops::Range<usize>>>,
                    SourceError<A::Error, Infallible, C>,
                >,
            >(),
            size_of::<
                Result<ControlFlow<(), ClaimId>, StoredRootError<A::Error, ClaimSourceError, C>>,
            >(),
            size_of::<Result<ClaimId, precision_claims::ClaimIdParseError>>(),
            size_of::<([u8; 32], &[u8], &str)>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(|source| replay_error(source.into()))?;
    let admitted = row.memory().reserve(bytes);
    if projection_checkpoint()
        .map_err(|source| replay_error(source.into()))?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _admitted =
        admitted.map_err(|source| replay_error(SourceError::Admission { offset: 0, source }))?;
    let ControlFlow::Continue(span) = row.object_member_span(&["id"]).map_err(replay_error)? else {
        return Ok(ControlFlow::Break(()));
    };
    let id = span
        .and_then(|span| row.identity_bytes().get(span))
        .and_then(|bytes| bytes.strip_prefix(b"\"")?.strip_suffix(b"\""))
        .and_then(|bytes| std::str::from_utf8(bytes).ok()?.parse().ok())
        .ok_or_else(|| replay_error(SourceError::UnreportedTypedFailure))?;
    Ok(ControlFlow::Continue(id))
}

fn open_claim_after_start<
    'source,
    'workspace,
    'resources,
    A,
    C,
    Output,
    Read,
    const READ_BYTES: u64,
    const HASH_REPLY_BYTES: u64,
>(
    bytes: &'source [u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    completion: (
        impl FnOnce(&[u8], Option<&Element>) -> Read,
        impl FnOnce(
            OpenClaim<'source, 'workspace, 'resources, A, C>,
            Option<Read>,
        )
            -> Result<ControlFlow<(), Output>, StoredRootError<A::Error, ClaimSourceError, C>>,
    ),
) -> Result<ControlFlow<(), Output>, StoredRootError<A::Error, ClaimSourceError, C>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    if CompactStoredPositions::<10>::supports_extent(bytes.len()) {
        open_claim_observing::<
            A,
            C,
            Output,
            Read,
            CompactStoredPositions<10>,
            READ_BYTES,
            HASH_REPLY_BYTES,
        >(bytes, mode, memory, checkpoint, completion)
    } else {
        open_claim_observing::<A, C, Output, Read, StoredPositions<10>, READ_BYTES, HASH_REPLY_BYTES>(
            bytes, mode, memory, checkpoint, completion,
        )
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
fn open_claim_observing<
    'source,
    'workspace,
    'resources,
    A,
    C,
    Output,
    Read,
    Positions,
    const READ_BYTES: u64,
    const HASH_REPLY_BYTES: u64,
>(
    bytes: &'source [u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    completion: (
        impl FnOnce(&[u8], Option<&Element>) -> Read,
        impl FnOnce(
            OpenClaim<'source, 'workspace, 'resources, A, C>,
            Option<Read>,
        )
            -> Result<ControlFlow<(), Output>, StoredRootError<A::Error, ClaimSourceError, C>>,
    ),
) -> Result<ControlFlow<(), Output>, StoredRootError<A::Error, ClaimSourceError, C>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    Positions: FieldwisePositions<10> + Copy,
{
    let (read, complete) = completion;
    let observation_bytes = size_of::<ContentObservation<'_, Positions>>();
    let scanner_bytes = ContentObservation::<Positions>::scanner_workspace_bytes();
    let selection_bytes = size_of::<Option<(SourcePosition, &Positions)>>().max(size_of::<(
        SourcePosition,
        &Positions,
        bool,
    )>());
    let observation_phase = scanner_bytes.max(selection_bytes);
    let bytes_needed = checked_workspace_size(
        0,
        &[
            observation_bytes,
            observation_phase,
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(|source| StoredRootError::Source {
        source: source.into(),
    })?;
    let frame = memory.reserve(bytes_needed);
    if projection_checkpoint()
        .map_err(|source| StoredRootError::Source {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = frame.map_err(|source| StoredRootError::Source {
        source: SourceError::Admission { offset: 0, source },
    })?;
    let mut content = ContentObservation::<Positions>::new(bytes);
    let ControlFlow::Continue((document, layout, _document_memory)) = parse_declared_started(
        bytes,
        memory,
        checkpoint,
        &Claim::MEMBERS,
        |bytes, event| {
            content.observe(bytes, event);
        },
    )
    .map_err(|source| StoredRootError::Source { source })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let released = frame.shrink((observation_phase - selection_bytes) as u64);
    debug_assert!(released);
    let selected = layout
        .as_ref()
        .and_then(|root| root.positions.get(0))
        .and_then(|position| {
            content
                .for_member(position)
                .map(|positions| (position, positions))
        });
    let Some((position, positions)) = selected else {
        drop(frame);
        return finish_open_with_read::<Claim, A, C, 3, (), _, Read, READ_BYTES>(
            document,
            mode,
            layout,
            checkpoint,
            |document, positions, _, _| {
                let members = CanonicalStoredMembers {
                    document,
                    positions,
                    context: StoredMemberContext::new(1, false),
                };
                Claim::validate_declared_model(document, &members).map(ControlFlow::from)
            },
            |members, _, _, (index, _), mode, sink| Claim::emit_member(members, index, mode, sink),
            (move |bytes, _| read(bytes, None), complete),
        );
    };
    let without_text = content.has_no_observed_name_or_detail();
    let attribution_bytes = AttributionObservation::proof_workspace_bytes::<A, C>();
    let (proof_bytes, proof_destination) = if without_text {
        (
            attribution_bytes,
            size_of::<ObservedContent<'source, Positions, ()>>(),
        )
    } else {
        (
            attribution_bytes.max(ContentObservation::<Positions>::name_workspace_bytes::<A, C>()),
            size_of::<ObservedContent<'source, Positions, NameAndDetail<'source>>>(),
        )
    };
    let requested =
        checked_workspace_size(0, &[proof_bytes, proof_destination]).map_err(|source| {
            StoredRootError::Source {
                source: source.into(),
            }
        })?;
    let admitted = frame.grow(requested);
    if projection_checkpoint()
        .map_err(|source| StoredRootError::Source {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| StoredRootError::Source {
        source: SourceError::Admission {
            offset: position.value(),
            source,
        },
    })?;
    let attribution = content.prove_attribution(&document, positions);
    if without_text {
        // The scanner did not supply a text occurrence that these readers
        // could prove. Build the actual native destination in its own phase.
        let observed = ObservedContent {
            position,
            positions: *positions,
            attribution,
            producer: content.prove_producer(&document, positions),
            text: (),
        };
        let released = frame.shrink((observation_bytes + selection_bytes + proof_bytes) as u64);
        debug_assert!(released);
        return finish_observed_claim::<_, _, _, _, _, _, READ_BYTES, HASH_REPLY_BYTES>(
            (document, layout, frame),
            mode,
            checkpoint,
            observed,
            (read, complete),
        );
    }
    let observed = ObservedContent {
        position,
        positions: *positions,
        attribution,
        text: NameAndDetail {
            name: content.prove_name(&document, positions),
            detail: content.prove_detail(document.bytes, positions),
        },
        producer: content.prove_producer(&document, positions),
    };
    let released = frame.shrink((observation_bytes + selection_bytes + proof_bytes) as u64);
    debug_assert!(released);
    if matches!(
        observed.text,
        NameAndDetail {
            name: None,
            detail: None
        }
    ) {
        let ObservedContent {
            position,
            positions,
            attribution,
            producer,
            text: _,
        } = observed;
        let narrowed = ObservedContent {
            position,
            positions,
            attribution,
            producer,
            text: (),
        };
        let old_width = size_of::<ObservedContent<'source, Positions, NameAndDetail<'source>>>();
        let released = frame.shrink((old_width - size_of_val(&narrowed)) as u64);
        debug_assert!(released);
        finish_observed_claim::<_, _, _, _, _, _, READ_BYTES, HASH_REPLY_BYTES>(
            (document, layout, frame),
            mode,
            checkpoint,
            narrowed,
            (read, complete),
        )
    } else {
        finish_observed_claim::<_, _, _, _, _, _, READ_BYTES, HASH_REPLY_BYTES>(
            (document, layout, frame),
            mode,
            checkpoint,
            observed,
            (read, complete),
        )
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "the completion owns the observed content it ends"
)]
#[expect(
    clippy::unreachable,
    reason = "the completed comparison keeps its proof"
)]
fn finish_observed_claim<
    'source,
    'workspace,
    'resources,
    A,
    C,
    Output,
    Read,
    Positions,
    Text,
    const READ_BYTES: u64,
    const HASH_REPLY_BYTES: u64,
>(
    (document, layout, frame): (
        SourceDocument<'source, 'workspace, 'resources, A, C>,
        Option<DeclaredLayout<'workspace, 'resources, A, 3>>,
        MemoryReservation<'workspace, 'resources, A>,
    ),
    mode: EmissionMode,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
    observed: ObservedContent<'source, Positions, Text>,
    (read, complete): (
        impl FnOnce(&[u8], Option<&Element>) -> Read,
        impl FnOnce(
            OpenClaim<'source, 'workspace, 'resources, A, C>,
            Option<Read>,
        )
            -> Result<ControlFlow<(), Output>, StoredRootError<A::Error, ClaimSourceError, C>>,
    ),
) -> Result<ControlFlow<(), Output>, StoredRootError<A::Error, ClaimSourceError, C>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    Positions: FieldwisePositions<10> + Copy,
    Text: ObservedNameAndDetail<'source>,
{
    let observed = &observed;
    finish_open_with_read::<Claim, A, C, 3, ClaimComparison<'source, Positions>, _, Read, READ_BYTES>(
        document,
        mode,
        layout,
        checkpoint,
        move |document, root_positions, comparison, comparison_frame| {
            let declaration_scratch = size_of::<(Option<NameRole>, Option<usize>)>() as u64;
            let text_fields = size_of::<IdentityTextObservations<'_, '_>>();
            let destination_bytes = size_of::<Option<ValidatedContent<'source>>>() as u64;
            let declaration_bytes = checked_workspace_size(
                declaration_scratch,
                &[
                    size_of::<Option<ValidatedContent<'source>>>(),
                    text_fields,
                    size_of::<MemoryReservation<'_, '_, A>>(),
                ],
            )
            .map_err(ModelProjectionError::<ClaimSourceError>::from)?;
            let declaration_frame = document.memory.reserve(declaration_bytes);
            if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let mut declaration_frame =
                declaration_frame.map_err(|source| ModelSourceError::Source {
                    source: SourceError::Admission {
                        offset: observed.position.value(),
                        source,
                    },
                })?;
            let mut declaration = None;
            // The destination is empty until every present field has validated.
            let released = declaration_frame.shrink(destination_bytes);
            debug_assert!(released);
            let declared = precision_wire_model::with_source_occurrence(0, || {
                let (producer, attribution, name, detail_position) =
                    observed.identity_texts(document.bytes);
                validate_content_fields(
                    document,
                    &observed.positions,
                    observed.position,
                    attribution,
                    name.map(CheckedName::role),
                    detail_position,
                    producer,
                    (&mut declaration, &mut declaration_frame),
                )
            })
            .map_err(|error| {
                error.map_domain(|source| {
                    ClaimSourceError::stored_content(source).at_stored_member(0)
                })
            })?;
            if declared.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let Some((declaration, mut address_spellings, native)) = declaration else {
                return Err(ModelSourceError::Source {
                    source: SourceError::UnreportedTypedFailure,
                });
            };
            // The semantic reader borrows the same observation on demand.
            // Field borrows from the declaration have already expired.
            let released = declaration_frame.shrink(declaration_scratch + text_fields as u64);
            debug_assert!(released);
            let validate = move |native: Option<&CheckedNativeFact<'source>>| -> Result<
                ControlFlow<()>,
                ModelSourceError<A::Error, ClaimSourceError, Infallible, C>,
            > {
                if native.is_none() {
                    // An absent native proof leaves no payload live while
                    // the common semantic and canonical paths proceed.
                    let bytes = size_of::<Option<ValidatedContent<'source>>>()
                        - size_of::<(
                            StoredClaimDeclaration,
                            super::claim_content::ContentAddressSpellings<'source>,
                        )>();
                    let retired = declaration_frame.shrink(bytes as u64);
                    debug_assert!(retired);
                }
                let native_value = native
                    .zip(observed.positions.get(VALUE_SLOT))
                    .and_then(|(proof, position)| proof.value_at(document.bytes, position));
                // The validator's result is pending while this same account reads the
                // semantic inputs. Only their additional width needs another debit.
                let receiving = size_of::<CheckedValue<A::Error, C, StoredClaimIdentityInputs>>()
                    .saturating_sub(size_of::<CheckedValue<A::Error, C, ()>>());
                let received = declaration_frame.grow(receiving as u64);
                if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                received.map_err(|source| ModelSourceError::Source {
                    source: SourceError::Admission {
                        offset: observed.position.value(),
                        source,
                    },
                })?;
                let spellings = &mut address_spellings;
                let validated = validate_declared_claim::<_, _, HASH_REPLY_BYTES>(
                    document,
                    || root_positions,
                    native_value,
                    move |bytes| observed.identity_texts(bytes),
                    &mut declaration_frame,
                    Some(&mut *comparison_frame),
                    size_of::<StoredClaimDeclaration>(),
                    move |members, frame| {
                        let direct = native_value.filter(|_| {
                            declaration.dependencies_empty
                                && !declaration.decision_present
                                && declaration.name_role.is_none()
                        });
                        let read = if declaration.name_role.is_some()
                            && declaration.dependencies_empty
                            && !declaration.decision_present
                        {
                            read_proved_name_identity(
                                document,
                                observed.position,
                                frame,
                                &declaration,
                            )
                        } else if let Some(native) = direct {
                            let admission = document.memory.admission();
                            let shares_live_admission =
                                admission.shares_live_and_source_admission();
                            let workspace = if shares_live_admission {
                                ClaimContent::stored_native_identity_workspace(native)
                            } else {
                                0
                            };
                            let read = if shares_live_admission
                                && admission.local_source_checkpoint_is_inert()
                                && admission.live_memory_admission_is_passive()
                                && std::ptr::eq(document.memory, frame.workspace())
                            {
                                document.with_inert_member_checkpoints::<ClaimContent, _>(
                                    observed.position,
                                    frame,
                                    (workspace, 0),
                                    |memory, checkpoints| {
                                        ClaimContent::read_proved_native_identity_using(
                                            &declaration,
                                            native,
                                            |at| checkpoints.check(at),
                                            || checkpoints.admit_empty(memory),
                                            |source| ModelSourceError::Domain { source },
                                        )
                                    },
                                )
                            } else {
                                document.with_proved_member::<ClaimContent, _>(
                                    observed.position,
                                    frame,
                                    workspace,
                                    |context| {
                                        ClaimContent::read_stored_native_identity_inputs(
                                            context,
                                            &declaration,
                                            native,
                                            shares_live_admission,
                                        )
                                    },
                                )
                            };
                            read.map_err(|error| error.map_domain(ClaimSourceError::stored_content))
                        } else {
                            members.read_checked_field::<ClaimContent, _, _>(
                                0,
                                observed.position.value(),
                                ClaimSourceError::stored_content,
                                |operation, source| {
                                    ClaimContent::read_stored_identity_inputs_with_native_value(
                                        operation,
                                        source,
                                        &declaration,
                                        native_value,
                                    )
                                },
                            )
                        };
                        if let Ok(ControlFlow::Continue(inputs)) = &read {
                            spellings
                                .retain_element_if_unchanged(declaration.element, inputs.element());
                        }
                        read.map_err(|error| error.map_domain(|source| source.at_stored_member(0)))
                    },
                )?;
                let ControlFlow::Continue(inputs) = validated else {
                    return Ok(ControlFlow::Break(()));
                };
                let admitted = comparison_frame
                    .grow(size_of::<Option<ClaimComparison<'source, Positions>>>() as u64);
                if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                admitted.map_err(|source| ModelSourceError::Source {
                    source: SourceError::Admission {
                        offset: observed.position.value(),
                        source,
                    },
                })?;
                let (producer, attribution, name, _) = observed.identity_texts(document.bytes);
                let compared = ContentComparison::new(
                    observed.positions,
                    name,
                    observed.text.detail().copied(),
                    producer,
                    native.map(CheckedNativeFact::spelling),
                    attribution.copied(),
                    address_spellings,
                    inputs,
                )
                .ok_or(ModelSourceError::Source {
                    source: SourceError::UnreportedTypedFailure,
                })?;
                *comparison = Some(ClaimComparison::Content(compared));
                drop(declaration_frame);
                Ok(ControlFlow::Continue(()))
            };
            let validated = match native {
                Some(native) => validate(Some(&native)),
                None => validate(None),
            };
            drop(frame);
            validated
        },
        |members, comparison, frame, (index, name_workspace), mode, sink| {
            if index == 0
                && let Some(ClaimComparison::Content(content)) = comparison.as_ref()
            {
                debug_assert!(std::ptr::eq(frame.workspace(), members.memory()));
                let emitted = content
                    .emit(members, mode, sink, name_workspace)
                    .map_err(|source| source.map_domain(ClaimSourceError::stored_content))?;
                if emitted == Some(Projection::Completed) {
                    let Some(ClaimComparison::Content(content)) = comparison.take() else {
                        unreachable!("the completed content comparison still owns its proof");
                    };
                    let (element, proved_root) = content.into_suffix();
                    *comparison = Some(ClaimComparison::Suffix(ComparedContent {
                        element,
                        proved_root,
                    }));
                    // Only the element and proof flag are still used by the
                    // suffix and the checked read after comparison.
                    let retired = size_of::<Option<ClaimComparison<'source, Positions>>>()
                        - size_of::<(Option<u8>, ComparedContent)>();
                    let released = frame.shrink(retired as u64);
                    debug_assert!(released);
                }
                return Ok(emitted);
            }
            if matches!(
                comparison,
                Some(ClaimComparison::Suffix(ComparedContent {
                    proved_root: true,
                    ..
                }))
            ) && let Some(projection) = emit_proved_scalar(members, index, sink)?
            {
                return Ok(Some(projection));
            }
            if index == 1
                && let Some(projection) =
                    emit_validated_claim_id(members, mode, sink, name_workspace)?
            {
                return Ok(Some(projection));
            }
            if index == 2
                && let Some(projection) = emit_validated_claim_status(members, mode, sink)?
            {
                return Ok(Some(projection));
            }
            Claim::emit_member(members, index, mode, sink)
        },
        (
            move |bytes, content| read(bytes, content.map(ClaimComparison::element)),
            complete,
        ),
    )
}

impl SourceModel for ClaimValidation {
    type Error = ClaimSourceError;

    fn classify_source_failure(source: &Self::Error) -> SourceFailureClass {
        Claim::classify_source_failure(source)
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, SourceDiagnosticFinalizationError> {
        Claim::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        match Claim::validate_stored_source(operation, source)? {
            Projection::Stopped => Ok(Projection::Stopped),
            // The checked entrance expects one delivery. The validation result has no claim view.
            Projection::Completed => Ok(visitor(&()).into()),
        }
    }
}

impl CheckedStoredObjectModel<3> for Claim {
    const MEMBERS: [&'static str; 3] = ["content", "id", "status"];
    const VALIDATE_DECLARED_MEMBERS: bool = true;

    fn validate_stored_model<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        document: &SourceDocument<'_, '_, '_, A, C>,
    ) -> Result<Projection, ModelSourceError<A::Error, Self::Error, Infallible, C>> {
        document.with_model_context::<ClaimValidation, Infallible>(&mut |_, _| {
            Ok(ControlFlow::Continue(()))
        })
    }

    fn validate_declared_model<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        document: &SourceDocument<'_, '_, '_, A, C>,
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>,
    ) -> CheckedModel<A::Error, C> {
        let offset = document.span().start;
        let frame = document
            .memory
            .reserve(size_of::<CheckedValue<A::Error, C, StoredClaimIdentityInputs>>() as u64);
        if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
            return Ok(Projection::Stopped);
        }
        let mut frame = frame.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission { offset, source },
        })?;
        validate_declared_claim::<_, _, 0>(
            document,
            || members.positions,
            None,
            |_| (None, None, None, None),
            &mut frame,
            None,
            0,
            |members, _| {
                members
                    .read_checked_field::<ClaimContent, _, _>(
                        0,
                        offset,
                        ClaimSourceError::stored_content,
                        ClaimContent::read_stored_identity_inputs,
                    )
                    .map_err(|error| error.map_domain(|source| source.at_stored_member(0)))
            },
        )
        .map(|checked| Projection::from(checked.map_continue(|_| ())))
    }

    fn emit_member<A: ResourceAdmission + ?Sized, C: Error + 'static>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>,
        index: usize,
        mode: EmissionMode,
        sink: &mut dyn EmissionSink,
    ) -> Result<Option<Projection>, StoredRootError<A::Error, Self::Error, C>> {
        match index {
            0 => members
                .emit_checked_object::<ClaimContent, 10>(index, mode, sink)
                .map_err(|source| source.map_domain(ClaimSourceError::stored_content)),
            1 => members.emit_checked_field::<ClaimId, _>(
                index,
                mode,
                sink,
                ClaimSourceError::stored_id,
            ),
            2 => members.emit_checked_field::<ClaimStatus, _>(
                index,
                mode,
                sink,
                ClaimSourceError::stored_status,
            ),
            _ => Ok(None),
        }
    }
}

fn read_proved_name_identity<'resources, A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'_, '_, 'resources, A, C>,
    position: SourcePosition,
    frame: &mut MemoryReservation<'_, 'resources, A>,
    declaration: &StoredClaimDeclaration,
) -> CheckedValue<A::Error, C, StoredClaimIdentityInputs> {
    let shared = document
        .memory
        .admission()
        .shares_live_and_source_admission();
    let terminal = size_of::<StoredClaimIdentityInputs>()
        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    let workspace = if shared {
        ClaimContent::stored_name_identity_workspace().max(terminal)
    } else {
        terminal
    };
    document
        .with_proved_member_reporting::<ClaimContent, _, Infallible>(
            position,
            frame,
            workspace,
            true,
            |context| {
                let ControlFlow::Continue(inputs) =
                    ClaimContent::read_stored_name_identity_inputs(context, declaration, shared)
                        .map_err(|source| ModelSourceError::Domain { source })?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                // Replay checks the token before the action. The model's original
                // provider still checks its selected verdict after entry admission.
                let checked = context
                    .checkpoint_at(position)
                    .map_err(ModelProjectionError::<<ClaimContent as SourceModel>::Error>::from)?;
                Ok(checked.map_continue(|()| inputs))
            },
        )
        .map_err(|error| error.map_domain(ClaimSourceError::stored_content))
}

#[expect(
    clippy::too_many_arguments,
    reason = "each carrier is passed by position and charged by its own type"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
fn validate_declared_claim<
    'row,
    'source: 'proof,
    'proof,
    'resources,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    const HASH_REPLY_BYTES: u64,
>(
    document: &SourceDocument<'source, '_, 'resources, A, C>,
    positions: impl Fn() -> &'row dyn PositionSlots<3>,
    native: Option<&StoredNativeValue<'_>>,
    observe_texts: impl Fn(&'source [u8]) -> IdentityTextObservations<'proof, 'source>,
    frame: &mut MemoryReservation<'_, 'resources, A>,
    comparison_frame: Option<&mut MemoryReservation<'_, 'resources, A>>,
    admitted_declaration: usize,
    read: impl FnOnce(
        &CanonicalStoredMembers<'_, '_, '_, 'resources, A, 3, C>,
        &mut MemoryReservation<'_, 'resources, A>,
    ) -> CheckedValue<A::Error, C, StoredClaimIdentityInputs>,
) -> CheckedValue<A::Error, C, StoredClaimIdentityInputs> {
    let reply = size_of::<CheckedValue<A::Error, C, StoredClaimIdentityInputs>>();
    let id_result = size_of::<CheckedValue<A::Error, C, Option<ClaimId>>>();
    let status_result =
        size_of::<CheckedValue<A::Error, C, Option<ClaimStatus>>>() + size_of::<ClaimId>();
    let scalars = checked_workspace_size(
        0,
        &[
            size_of::<StoredClaimIdentityInputs>(),
            id_result.max(status_result),
        ],
    )
    .map_err(ModelProjectionError::<ClaimSourceError>::from)?
    .saturating_sub(reply as u64);
    let inputs_and_id = checked_workspace_size(
        0,
        &[size_of::<StoredClaimIdentityInputs>(), size_of::<ClaimId>()],
    )
    .map_err(ModelProjectionError::<ClaimSourceError>::from)?;
    let input_bytes = inputs_and_id.saturating_sub(reply as u64);
    let unused_reply = (reply as u64).saturating_sub(inputs_and_id);
    let text_selection = size_of::<IdentityTextObservations<'_, '_>>() as u64;
    let select_text_bytes =
        size_of::<(&[u8], &IdentityTextObservations<'_, '_>)>() as u64 + text_selection;
    let selection_phase = input_bytes.checked_add(select_text_bytes).ok_or_else(|| {
        ModelProjectionError::<ClaimSourceError>::from(
            precision_wire_model::ProjectionError::WorkspaceSizeOverflow,
        )
    })?;
    let scalars = scalars.max(selection_phase);
    // The caller's result is empty during semantics. Later it holds the
    // validated inputs while the id, status and hash phases run in sequence.
    let later = checked_workspace_size(
        0,
        &[
            size_of::<StoredClaimIdentityInputs>(),
            size_of::<ClaimId>(),
            size_of::<CheckedModel<A::Error, C>>(),
        ],
    )
    .map_err(ModelProjectionError::<ClaimSourceError>::from)?
    .saturating_sub(reply as u64);
    let enclosing_view = size_of::<&CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>>();
    let access = size_of_val(&positions).saturating_sub(enclosing_view);
    let view_owner = comparison_frame.as_ref().map_or(0, size_of_val);
    let retained = checked_workspace_size(0, &[size_of_val(&observe_texts), access, view_owner])
        .map_err(ModelProjectionError::<ClaimSourceError>::from)?;
    // The declaration moves into the semantic reader from the same reservation.
    let read_bytes = size_of_val(&read);
    let additional =
        read_bytes
            .checked_sub(admitted_declaration)
            .ok_or(ModelSourceError::Source {
                source: SourceError::UnreportedTypedFailure,
            })?;
    let entry = checked_workspace_size(retained, &[additional])
        .map_err(ModelProjectionError::<ClaimSourceError>::from)?;
    if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let admitted = frame.grow(entry);
    if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission {
            offset: document.span().start,
            source,
        },
    })?;
    let offset = document.span().start;
    let (inputs, declared) = {
        let members = CanonicalStoredMembers {
            document,
            positions: positions(),
            context: StoredMemberContext::new(1, false),
        };
        let ControlFlow::Continue(inputs) = read(&members, frame)? else {
            return Ok(ControlFlow::Break(()));
        };
        let released = frame.shrink(read_bytes as u64);
        debug_assert!(released);
        let admitted = frame.grow(scalars);
        if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission { offset, source },
        })?;
        let ControlFlow::Continue(declared) = members
            .read_literal_field::<ClaimId, _>(
                1,
                offset,
                frame,
                ClaimSourceError::stored_id,
                CLAIM_ID_SCRATCH,
                read_claim_id_literal,
            )
            .map_err(|error| error.map_domain(|source| source.at_stored_member(1)))?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if members
            .read_literal_field::<ClaimStatus, _>(
                2,
                offset,
                frame,
                ClaimSourceError::stored_status,
                enum_text_workspace::<ClaimStatus>(),
                read_status_literal,
            )
            .map_err(|error| error.map_domain(|source| source.at_stored_member(2)))?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        (inputs, declared)
    };
    // The literal field cursors and status reply have ended. Only the
    // selected text arguments will be transferred into the identity proof.
    let texts = observe_texts(document.bytes);
    let released = frame.shrink(scalars - input_bytes - text_selection);
    debug_assert!(released);
    let content = positions().get(0).ok_or(ModelSourceError::Source {
        source: SourceError::UnreportedTypedFailure,
    })?;
    // The native hash uses only the content occurrence. The member view
    // and its original access arguments retire until the comparison.
    let view_bytes = size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>>() as u64;
    let mut parked_view = comparison_frame.filter(|frame| {
        native.is_some()
            && document
                .memory
                .admission()
                .live_memory_admission_is_passive()
            && std::ptr::eq(frame.workspace(), document.memory)
    });
    if let Some(frame) = parked_view.as_deref_mut() {
        let released = frame.shrink(view_bytes);
        debug_assert!(released);
    }
    let proved = match texts {
        (Some(producer), Some(attribution), name, detail) if native.is_some() || name.is_some() => {
            let origins = (producer, attribution);
            let transferred = size_of_val(&origins)
                + if native.is_some() {
                    0
                } else {
                    size_of::<(&CheckedName<'_>, Option<SourcePosition>)>()
                };
            let released = frame.shrink(text_selection - transferred as u64);
            debug_assert!(released);
            // The inputs and identifier remain live. The hash verdict first
            // uses the capacity left in their admitted receiving slot.
            let proof_reply = size_of::<
                Result<
                    Option<Projection>,
                    ModelSourceError<A::Error, ClaimSourceError, Infallible, C>,
                >,
            >()
            .max(size_of::<CheckedValue<A::Error, C, ()>>()) as u64;
            // The reverse-index backend has no result while its row is
            // borrowed. Only the native identity verdict uses that space.
            let backend = if native.is_some() {
                HASH_REPLY_BYTES
            } else {
                0
            };
            let proof_reply = proof_reply
                .saturating_sub(unused_reply)
                .saturating_sub(backend);
            // `compare` funded its own model verdict before entering this
            // callback. It is still vacant during native identity work.
            let comparison_reply = if parked_view.is_some()
                && document
                    .memory
                    .admission()
                    .local_source_checkpoint_is_inert()
                && document
                    .memory
                    .admission()
                    .shares_live_and_source_admission()
            {
                size_of::<CheckedValue<A::Error, C, ()>>() as u64
            } else {
                0
            };
            let borrowed_reply = proof_reply.min(comparison_reply);
            let proof_reply = proof_reply - borrowed_reply;
            let admitted = frame.grow(proof_reply);
            if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            admitted.map_err(|source| ModelSourceError::Source {
                source: SourceError::Admission {
                    offset: content.value(),
                    source,
                },
            })?;
            let proved = if let Some(native) = native {
                prove_declared_identity(
                    document,
                    content,
                    native,
                    origins,
                    &inputs,
                    (&declared, comparison_reply - borrowed_reply),
                    frame,
                )
            } else if let Some(name) = name {
                prove_declared_name_identity(
                    document,
                    content,
                    origins,
                    (name, detail),
                    &inputs,
                    declared,
                    frame,
                )
            } else {
                Ok(None)
            };
            let released = frame.shrink(proof_reply);
            debug_assert!(released);
            proved?
        }
        _ => {
            let released = frame.shrink(text_selection);
            debug_assert!(released);
            None
        }
    };
    if matches!(proved, Some(Projection::Stopped)) {
        return Ok(ControlFlow::Break(()));
    }
    if let Some(frame) = parked_view {
        frame
            .grow(view_bytes)
            .map_err(|source| ModelSourceError::Source {
                source: SourceError::Admission { offset, source },
            })?;
    }
    // Retain the full replay only when the checked leaves cannot supply the identity.
    let (projected, identity_bytes) = if let Some(projected) = proved {
        (projected, input_bytes)
    } else {
        let action = |operation: &ModelOperation<'_, '_, '_, ClaimSourceError>,
                      source: SourceNode<'_>| {
            Claim::validate_stored_identity_with_native_value(
                operation, source, declared, &inputs, native,
            )
        };
        let active = checked_workspace_size(
            later,
            &[
                size_of_val(&action),
                size_of::<Option<(&mut MemoryReservation<'_, 'resources, A>, &mut u64)>>(),
                size_of::<u64>(),
            ],
        )
        .map_err(ModelProjectionError::<ClaimSourceError>::from)?;
        // The original checkpoint or reservation attempt can outlive
        // a selected projection verdict until entry has finished.
        let original = size_of::<Result<(), C>>().max(size_of::<
            Result<MemoryReservation<'_, 'resources, A>, A::Error>,
        >());
        let verdict = size_of::<Result<ControlFlow<()>, ModelProjectionError<Infallible>>>();
        let mut temporary = checked_workspace_size(0, &[original, verdict])
            .map_err(ModelProjectionError::<ClaimSourceError>::from)?;
        let requested = (active - input_bytes)
            .checked_add(temporary)
            .and_then(|bytes| bytes.checked_add(select_text_bytes))
            .ok_or_else(|| {
                ModelProjectionError::<ClaimSourceError>::from(
                    precision_wire_model::ProjectionError::WorkspaceSizeOverflow,
                )
            })?;
        let admitted = frame.grow(requested);
        if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission { offset, source },
        })?;
        let members = CanonicalStoredMembers {
            document,
            positions: positions(),
            context: StoredMemberContext::new(1, false),
        };
        let texts = observe_texts(document.bytes);
        let released = frame.shrink(select_text_bytes - text_selection);
        debug_assert!(released);
        let projected =
            replay_declared_identity(&members, content, texts, (frame, &mut temporary), action);
        let released = frame.shrink(text_selection);
        debug_assert!(released);
        if temporary != 0 {
            let retired = frame.shrink(temporary);
            debug_assert!(retired);
        }
        (projected?, active)
    };
    let result = match projected {
        Projection::Completed => ControlFlow::Continue(inputs),
        Projection::Stopped => ControlFlow::Break(()),
    };
    let released = frame.shrink(retained + identity_bytes);
    debug_assert!(released);
    Ok(result)
}

fn prove_declared_identity<'resources, A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'_, '_, 'resources, A, C>,
    content: SourcePosition,
    native: &StoredNativeValue<'_>,
    fields: (&CheckedProducer, &ValidatedAttribution<'_>),
    inputs: &StoredClaimIdentityInputs,
    (declared, vacant_caller_reply): (&ClaimId, u64),
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> Result<Option<Projection>, ModelSourceError<A::Error, ClaimSourceError, Infallible, C>> {
    let scan = NativeIdentityText::scan_bytes();
    let text_bytes = size_of::<NativeIdentityText<'_, '_>>();
    let bytes = checked_workspace_size(scan as u64, &[text_bytes])
        .map_err(ModelProjectionError::<ClaimSourceError>::from)?;
    let admission = document.memory.admission();
    let shared = admission.shares_live_and_source_admission();
    let compact = shared
        && admission.live_memory_admission_is_passive()
        && admission.local_source_checkpoint_is_inert()
        && std::ptr::eq(document.memory, frame.workspace());
    let compact_preparation = text_bytes + PlainNativeIdentityText::preparation_bytes();
    let transferred = size_of_val(&fields) as u64;
    let compact = compact
        && (compact_preparation as u64 <= bytes
            || document
                .memory
                .retained_bytes()
                .checked_add(compact_preparation as u64 - transferred)
                .and_then(|extent| admission.check_pass_memory_extent(extent))
                .is_some_and(|checked| checked.is_ok()));
    let preparation = if compact {
        bytes.max(compact_preparation as u64)
    } else {
        bytes
    };
    // These two origins already moved from the caller's selection.
    let admitted = frame.grow(preparation - transferred);
    if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    admitted.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission {
            offset: content.value(),
            source,
        },
    })?;
    let (producer, attribution) = fields;
    let text = NativeIdentityText {
        producer,
        attribution,
    };
    if compact
        && admission
            .local_source_checkpoint()
            .is_some_and(|check| check.is_ok())
        && let Some(plain) = PlainNativeIdentityText::checked(&text)
        && inputs.accepts_proved_native_identity(native, &text)
    {
        let retained = size_of_val(&plain) as u64;
        let released = frame.shrink(preparation - retained);
        debug_assert!(released);
        let workspace = Claim::proved_plain_native_identity_workspace(
            native,
            PlainNativeIdentityText::read_bytes(),
        );
        let result = document
            .with_inert_member_checkpoints::<Claim, _>(
                content,
                frame,
                (workspace, vacant_caller_reply),
                |_, original| {
                    Claim::validate_proved_plain_native_identity(
                        declared,
                        inputs,
                        native,
                        &plain,
                        |at| original.check(at),
                    )
                    .map_err(|source| ModelSourceError::Domain { source })
                },
            )
            .map(|flow| Some(Projection::from(flow)));
        let released = frame.shrink(retained);
        debug_assert!(released);
        return result;
    }
    let eligible = text.has_plain_fields() && inputs.accepts_proved_native_identity(native, &text);
    let released = frame.shrink(preparation - text_bytes as u64);
    debug_assert!(released);
    let result = if eligible {
        let workspace = Claim::proved_native_identity_workspace(native, scan, shared);
        document
            .with_proved_member::<Claim, _>(content, frame, workspace, |context| {
                Claim::validate_proved_native_identity(
                    context, *declared, inputs, native, &text, shared,
                )
            })
            .map(|flow| Some(Projection::from(flow)))
    } else {
        Ok(None)
    };
    let released = frame.shrink(text_bytes as u64);
    debug_assert!(released);
    result
}

fn prove_declared_name_identity<'resources, A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'_, '_, 'resources, A, C>,
    content: SourcePosition,
    fields: (&CheckedProducer, &ValidatedAttribution<'_>),
    (name, detail): (&CheckedName<'_>, Option<SourcePosition>),
    inputs: &StoredClaimIdentityInputs,
    declared: ClaimId,
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> Result<Option<Projection>, ModelSourceError<A::Error, ClaimSourceError, Infallible, C>> {
    let retained = checked_workspace_size(
        0,
        &[
            size_of::<NativeIdentityText<'_, '_>>(),
            size_of::<NameIdentityText<'_, '_, '_>>(),
            size_of::<Option<bool>>(),
        ],
    )
    .map_err(ModelProjectionError::<ClaimSourceError>::from)?;
    // The caller delivered the common origins and the name evidence together.
    let transferred =
        size_of_val(&fields) + size_of::<(&CheckedName<'_>, Option<SourcePosition>)>();
    let admitted = frame.grow(retained - transferred as u64);
    if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    admitted.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission {
            offset: content.value(),
            source,
        },
    })?;
    let (producer, attribution) = fields;
    let common = NativeIdentityText {
        producer,
        attribution,
    };
    let shared = document
        .memory
        .admission()
        .shares_live_and_source_admission();
    let text = NameIdentityText {
        common: &common,
        name,
        detail,
        replay: None,
        shared_admission: shared,
    };
    let result = if inputs.accepts_proved_name_identity(&text) {
        let workspace =
            Claim::proved_name_identity_workspace(NameIdentityText::delivery_bytes(shared), shared);
        document
            .with_proved_member_text::<Claim, _, precision_claims::StoredTextReplayFailure>(
                content,
                frame,
                workspace,
                |context, replay| {
                    let text = NameIdentityText {
                        replay: Some(replay),
                        ..text
                    };
                    Claim::validate_proved_name_identity(context, declared, inputs, &text, shared)
                },
            )
            .map(|flow| Some(Projection::from(flow)))
    } else {
        Ok(None)
    };
    let released = frame.shrink(retained);
    debug_assert!(released);
    result
}

fn replay_declared_identity<'resources, A: ResourceAdmission + ?Sized, C: Error + 'static>(
    members: &CanonicalStoredMembers<'_, '_, '_, 'resources, A, 3, C>,
    content: SourcePosition,
    texts: IdentityTextObservations<'_, '_>,
    preparation: (&mut MemoryReservation<'_, 'resources, A>, &mut u64),
    mut action: impl FnMut(
        &ModelOperation<'_, '_, '_, ClaimSourceError>,
        SourceNode<'_>,
    ) -> Result<Projection, ClaimSourceError>,
) -> CheckedModel<A::Error, C> {
    let document = members.document;
    let (producer, attribution, name, detail) = texts;
    if matches!(texts, (None, None, None, None)) {
        return document.with_member_verdict::<Claim>(
            content,
            members.context.depth(),
            None,
            &mut action,
            Some(preparation),
        );
    }
    let construction = checked_workspace_size(
        0,
        &[
            size_of::<Option<[SourcePosition; 3]>>(),
            size_of::<[Option<SourcePosition>; 3]>(),
            size_of::<(Option<SourcePosition>, Option<SourcePosition>)>(),
        ],
    )
    .map_err(ModelProjectionError::<ClaimSourceError>::from)?;
    let bytes = checked_workspace_size(
        construction,
        &[
            size_of::<ClaimTextPaths<'_>>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(ModelProjectionError::<ClaimSourceError>::from)?;
    let frame = document.memory.reserve(bytes);
    if model_projection_checkpoint::<ClaimSourceError>()?.is_break() {
        return Ok(Projection::Stopped);
    }
    let mut frame = frame.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission {
            offset: content.value(),
            source,
        },
    })?;
    let paths = ClaimTextPaths::from_checked_fields(
        document.bytes,
        content,
        producer.map(CheckedProducer::identity_positions),
        attribution.map_or([None; 3], ValidatedAttribution::identity_texts),
        name.map(CheckedName::identity_position),
        detail,
    );
    let released = frame.shrink(construction);
    debug_assert!(released);
    document.with_member_verdict::<Claim>(
        content,
        members.context.depth(),
        Some(&paths),
        &mut action,
        Some(preparation),
    )
}

fn read_claim_id_literal(bytes: &[u8]) -> Option<(ClaimId, &[u8])> {
    let (digest, tail) = read_digest(bytes.strip_prefix(b"\"")?)?;
    Some((
        ClaimId::from_digest(*digest.digest()),
        tail.strip_prefix(b"\"")?,
    ))
}

/// Confirms the remaining bytes before the shorter emission can change checkpoint cadence.
pub(super) fn claim_suffix_is_canonical<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    claim: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>,
    after_content: usize,
) -> bool {
    let verify = || {
        let bytes = claim.document.bytes;
        let id = declared_member_value(bytes.get(after_content..)?, "id", false)?;
        if claim.positions.get(1)?.value() != bytes.len() - id.len() {
            return None;
        }
        let status = declared_member_value(id.get(sha256_literal(id)?.len()..)?, "status", false)?;
        if claim.positions.get(2)?.value() != bytes.len() - status.len() {
            return None;
        }
        let (_, tail) = read_status_literal(status)?;
        (tail == b"}").then_some(())
    };
    verify().is_some()
}

#[derive(Debug)]
struct BorrowedClaimIdText<'source>(&'source [u8; SHA256_HEX_CHARS]);

impl crate::codec::emission::CheckedEmissionRepresentation for BorrowedClaimIdText<'_> {
    fn emit_with_context(
        &self,
        _: EmissionMode,
        sink: &mut dyn EmissionSink,
        cancellation: &mut dyn FnMut() -> ControlFlow<()>,
        context: SourceContext<'_>,
    ) -> Result<(), EmissionError> {
        crate::codec::emission::emit_character_text_with_context(self, sink, cancellation, context)
    }
}

impl WireCharacters for BorrowedClaimIdText<'_> {
    fn utf8_len(&self) -> usize {
        self.0.len()
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        // The original literal reader has checked every hexadecimal digit.
        for &digit in self.0 {
            visitor(char::from(digit))?;
        }
        ControlFlow::Continue(())
    }
}

/// Reuses a checked digest's canonical characters after replaying its
/// original token under the document checkpoint.
fn emit_validated_claim_id<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>,
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
    name_workspace: u64,
) -> Result<Option<Projection>, StoredRootError<A::Error, ClaimSourceError, C>> {
    let Some(position) = members.positions.get(1) else {
        return Ok(None);
    };
    let offset = position.value();
    let lexing = size_of::<(&[u8], Option<&[u8]>, Option<&[u8; SHA256_HEX_CHARS]>)>();
    let replay_failure =
        |source: precision_wire_model::ProjectionError| StoredRootError::ReplaySource {
            source: source.into(),
        };
    let active = size_of::<&CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>>()
        + size_of::<EmissionMode>()
        + size_of::<&mut dyn EmissionSink>();
    let preparing = lexing + size_of::<usize>();
    let active = checked_workspace_size(
        0,
        &[
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<Option<BorrowedClaimIdText<'_>>>(),
            active,
        ],
    )
    .map_err(replay_failure)?;
    let preparing = checked_workspace_size(active, &[preparing]).map_err(replay_failure)?;
    let frame = members
        .memory()
        .reserve(preparing.saturating_sub(name_workspace));
    if projection_checkpoint().map_err(replay_failure)?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    let mut frame = frame.map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::Admission { offset, source },
    })?;
    let Some(text) = members
        .document
        .bytes
        .get(offset..)
        .and_then(sha256_literal)
        .and_then(|literal| literal.get(1..)?.first_chunk())
    else {
        return Ok(None);
    };
    let kept = active.saturating_sub(name_workspace);
    let retired = frame.shrink(frame.retained_bytes() - kept);
    debug_assert!(retired);
    members.emit_validated_member::<ClaimId, _, _>(
        1,
        &BorrowedClaimIdText(text),
        mode,
        sink,
        ClaimSourceError::stored_id,
        name_workspace.saturating_sub(active),
    )
}

struct ClaimStatusText(ClaimStatus);

impl crate::codec::emission::CheckedEmissionRepresentation for ClaimStatusText {
    fn emit_with_context(
        &self,
        _: EmissionMode,
        sink: &mut dyn EmissionSink,
        cancellation: &mut dyn FnMut() -> ControlFlow<()>,
        context: SourceContext<'_>,
    ) -> Result<(), EmissionError> {
        crate::codec::emission::emit_utf8_text_with_context(
            claim_status_label(self.0),
            sink,
            cancellation,
            context,
        )
    }
}

fn emit_validated_claim_status<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>,
    mode: EmissionMode,
    sink: &mut dyn EmissionSink,
) -> Result<Option<Projection>, StoredRootError<A::Error, ClaimSourceError, C>> {
    let Some(position) = members.positions.get(2) else {
        return Ok(None);
    };
    let offset = position.value();
    let replay_failure =
        |source: precision_wire_model::ProjectionError| StoredRootError::ReplaySource {
            source: source.into(),
        };
    let preparing = enum_text_workspace::<ClaimStatus>() + size_of::<usize>();
    let bytes = checked_workspace_size(
        preparing as u64,
        &[
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<Option<ClaimStatus>>().max(size_of::<ClaimStatusText>()),
            size_of::<(
                &CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>,
                EmissionMode,
                &mut dyn EmissionSink,
            )>(),
        ],
    )
    .map_err(replay_failure)?;
    let frame = members.memory().reserve(bytes);
    if projection_checkpoint().map_err(replay_failure)?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    let mut frame = frame.map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::Admission { offset, source },
    })?;
    let Some((status, _)) = members
        .document
        .bytes
        .get(offset..)
        .and_then(read_status_literal)
    else {
        return Ok(None);
    };
    let retired = frame.shrink(preparing as u64);
    debug_assert!(retired);
    members.emit_validated_label::<ClaimStatus, _, _>(
        2,
        &ClaimStatusText(status),
        claim_status_label(status),
        mode,
        sink,
        ClaimSourceError::stored_status,
    )
}

fn emit_proved_scalar<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3, C>,
    index: usize,
    sink: &mut dyn EmissionSink,
) -> Result<Option<Projection>, StoredRootError<A::Error, ClaimSourceError, C>> {
    let (key, scan, authority) = match index {
        1 => (
            b"\"id\":".as_slice(),
            size_of::<std::slice::Iter<'_, u8>>(),
            member_authority_bytes::<ClaimId, A, C>(),
        ),
        2 => (
            b"\"status\":".as_slice(),
            enum_text_workspace::<ClaimStatus>(),
            member_authority_bytes::<ClaimStatus, A, C>(),
        ),
        _ => return Ok(None),
    };
    let Some(position) = members.positions.get(index) else {
        return Ok(None);
    };
    let offset = position.value();
    let document = members.document;
    if offset
        .checked_sub(key.len())
        .and_then(|start| document.bytes.get(start..offset))
        != Some(key)
    {
        return Ok(None);
    }
    let phase = scan.max(authority);
    let replay_failure =
        |source: precision_wire_model::ProjectionError| StoredRootError::ReplaySource {
            source: source.into(),
        };
    let bytes = checked_workspace_size(
        phase as u64,
        &[
            size_of::<Option<&[u8]>>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<(SourcePosition, &[u8], &mut dyn EmissionSink)>(),
        ],
    )
    .map_err(replay_failure)?;
    let frame = document.memory.reserve(bytes);
    if projection_checkpoint().map_err(replay_failure)?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    let mut frame = frame.map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::Admission { offset, source },
    })?;
    let spelling = document.bytes.get(offset..).and_then(|bytes| match index {
        1 => sha256_literal(bytes),
        _ => read_status_literal(bytes).and_then(|(_, tail)| bytes.get(..bytes.len() - tail.len())),
    });
    let Some(spelling) = spelling else {
        return Ok(None);
    };
    let checked = match index {
        1 => check_member_authority::<ClaimId, A, C>(document, offset)
            .map_err(|error| error.map_domain(ClaimSourceError::stored_id)),
        _ => check_member_authority::<ClaimStatus, A, C>(document, offset)
            .map_err(|error| error.map_domain(ClaimSourceError::stored_status)),
    }
    .map_err(validation_failure)?;
    if checked.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    let released = frame.shrink(phase as u64);
    debug_assert!(released);
    emit_checked_bytes(spelling, document, position, sink).map(Some)
}

fn read_status_literal(bytes: &[u8]) -> Option<(ClaimStatus, &[u8])> {
    read_enum_text(
        bytes,
        &[ClaimStatus::Active, ClaimStatus::Retracted],
        claim_status_label,
    )
}

fn claim_status_label(status: ClaimStatus) -> &'static str {
    match status {
        ClaimStatus::Active => "active",
        ClaimStatus::Retracted => "retracted",
    }
}
