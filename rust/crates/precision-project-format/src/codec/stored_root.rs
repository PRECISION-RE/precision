//! Bounded canonical validation of a stored root.
//!
//! The one entry through which the product judges stored bytes against a declared root: the text is validated as a
//! document, projected through the root's source model without constructing the owned value, and the canonical
//! emission of that projection is compared with the stored bytes as it is produced. Nothing proportional to the
//! length of the text is allocated: the source model, the emission and the comparison all stream.

use std::{error::Error, marker::PhantomData, ops::ControlFlow};

use precision_resource_bounds::{ResourceAdmission, ScopedMemory};
use precision_wire_model::{
    Projection, ProjectionError, SourceContext, SourceModel, SourceNode, WireValue,
    projection_checkpoint,
};

use super::{
    CompareSink, EmissionError, EmissionMode, ModelSourceError, SourceDocument, StoredRootError,
    emit_scoped,
};

mod analysis_request;
mod analysis_revision;
mod attribution;
mod canonical_literal;
mod stored_root_flow;
use stored_root_flow::StoredRootFlow;
mod spelling;
use spelling::{before_tail, in_canonical_order};
mod member_replay_outcome;
use member_replay_outcome::MemberReplayOutcome;
mod member_context;
#[doc(hidden)]
pub use member_context::{RootStoredMemberContext, StoredFieldsContext, StoredMemberContext};
mod checked_members;
pub use checked_members::{CheckedStoredObjectModel, open_stored_object_checked};
mod claim;
pub use claim::read_exact_stored_claim_index_checked;
#[doc(hidden)]
pub use claim::read_exact_stored_claim_index_checked_in_backend_reply;
pub use claim::{
    open_stored_claim_checked, open_stored_claim_with_keys_checked,
    read_stored_claim_element_span_checked, read_stored_claim_id_checked,
    read_stored_claim_index_checked,
};
mod claim_content;
mod declared_object;
mod declared_root;
pub use declared_object::CanonicalStoredObject;
pub use value::StoredMemberLocations;
mod element;
pub use element::is_canonical_stored_element;
mod fieldwise;
pub use fieldwise::{
    ObservedRecordField, ObservedRecordLayout, StoredInspectionFields, StoredInspectionReply,
    StoredMemberReplay, StoredMemberVisitor, StoredObjectModel, StoredObjectObservation,
    StoredObjectObservationLoan, StoredScalar, inspect_stored_object_in,
    inspect_stored_object_observing_in, inspect_stored_object_with_admitted_observation_in,
    open_stored_object, open_stored_object_with_members, open_stored_object_with_members_in,
};
mod native_reference;
pub use native_reference::is_canonical_stored_virtual_address;
mod member_literal;
mod native_fact;
mod nested;
mod output_scope;
pub use member_literal::{StoredFirstText, StoredMemberLiteral};
mod member_validation;
pub use member_validation::{
    StoredLastMemberValidation, StoredMemberValidation, StoredTerminalMemberValidation,
};
mod positions;
pub(in crate::codec) use positions::StoredPositions;
mod read_evidence;
mod resource_map;
pub use resource_map::{StoredResourceMap, StoredResourceMembership, open_stored_resource_map};
mod value;
use super::source::SourceFlow;
#[doc(hidden)]
pub use value::{
    CanonicalStoredMember, CanonicalStoredTail, CanonicalStoredTerminal, CompactStoredObject,
    StoredTerminalLocations,
};
pub use value::{CanonicalStoredValue, CanonicalStoredValues};
#[doc(hidden)]
pub use value::{CompactStoredSpan, Span as WideStoredSpan, StoredValueSpan};

/// A complete canonical row and its original typed, replayable source.
#[derive(Debug)]
pub struct CanonicalStoredRoot<
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    Root,
    C: Error + 'static = std::convert::Infallible,
> {
    document: SourceDocument<'source, 'workspace, 'resources, A, C>,
    root: PhantomData<fn() -> Root>,
}

/// Selected members of one stored JSON document.
///
/// The lookup scope lends the positions. Member replay uses the original bytes and account and
/// starts at the depth of a member of that document.
#[derive(Debug)]
pub struct CanonicalStoredMembers<
    'row,
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    const N: usize,
    C: Error + 'static = std::convert::Infallible,
    Context = StoredMemberContext,
> {
    document: &'row SourceDocument<'source, 'workspace, 'resources, A, C>,
    positions: &'row dyn positions::PositionSlots<N>,
    context: Context,
}

/// A selection whose members are proved at depth one of a canonical document.
pub type CanonicalStoredRootMembers<'row, 'source, 'workspace, 'resources, A, const N: usize> =
    CanonicalStoredMembers<
        'row,
        'source,
        'workspace,
        'resources,
        A,
        N,
        std::convert::Infallible,
        RootStoredMemberContext,
    >;

impl<
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    const N: usize,
    C: Error + 'static,
    Context: StoredFieldsContext,
> CanonicalStoredMembers<'_, '_, 'workspace, 'resources, A, N, C, Context>
{
    /// Original scoped account for every selected member.
    #[must_use]
    pub const fn memory(&self) -> &'workspace ScopedMemory<'resources, A> {
        self.document.memory
    }

    /// Whether a member starts at the exact unescaped JSON spelling of the expected string.
    ///
    /// This predicate selects a layout. It does not certify the row or any other member.
    #[must_use]
    pub fn has_text(&self, index: usize, expected: &str) -> bool {
        if expected
            .bytes()
            .any(|byte| byte < 0x20 || matches!(byte, b'"' | b'\\'))
        {
            return false;
        }
        let Some(position) = self.positions.get(index) else {
            return false;
        };
        self.document
            .bytes
            .get(position.value()..)
            .and_then(|value| value.strip_prefix(b"\""))
            .and_then(|value| value.strip_prefix(expected.as_bytes()))
            .is_some_and(|value| value.first() == Some(&b'"'))
    }

    /// Whether the member starts with the given exact object spelling.
    ///
    /// This only selects a declared layout. The complete member still requires proof.
    #[must_use]
    pub fn has_object_prefix(&self, index: usize, prefix: &[u8]) -> bool {
        let Some(position) = self.positions.get(index) else {
            return false;
        };
        prefix.first() == Some(&b'{')
            && self
                .document
                .bytes
                .get(position.value()..)
                .is_some_and(|bytes| bytes.starts_with(prefix))
    }

    pub(super) fn is_text(&self, index: usize) -> bool {
        self.positions
            .get(index)
            .and_then(|position| self.document.bytes.get(position.value()))
            == Some(&b'"')
    }

    /// Whether the selected member is an explicit null, if the member is present.
    #[must_use]
    pub fn is_null(&self, selected: usize) -> Option<bool> {
        let start = self.positions.get(selected)?.value();
        Some(self.document.bytes.get(start..)?.starts_with(b"null"))
    }

    /// Projects a selected member through its declared source model.
    ///
    /// An absent member returns `None`. A consumer stop returns `Some(Projection::Stopped)`.
    ///
    /// # Errors
    /// Original member replay, model or consumer refusal.
    pub fn replay<Member: SourceModel, Visitor: Error + 'static>(
        &self,
        selected: usize,
        visitor: &mut impl FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, Visitor>,
    ) -> MemberReplayOutcome<A::Error, Member::Error, Visitor, C> {
        self.replay_in_reply::<Member, Visitor>(selected, 0, visitor)
    }

    fn replay_in_reply<Member: SourceModel, Visitor: Error + 'static>(
        &self,
        selected: usize,
        pending_reply: usize,
        visitor: &mut impl FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, Visitor>,
    ) -> MemberReplayOutcome<A::Error, Member::Error, Visitor, C> {
        let Some(position) = self.positions.get(selected) else {
            return Ok(None);
        };
        self.document
            .with_member_model::<Member, Visitor>(
                position,
                self.context.depth(),
                pending_reply,
                visitor,
            )
            .map(Some)
    }

    /// Runs a checked direct action on a selected member in the original document.
    ///
    /// An absent member returns `None`. The caller admits the action's state and result.
    ///
    /// # Errors
    /// Original source, model, checkpoint, admission or consumer refusal.
    pub fn replay_local_action<Member: SourceModel, Visitor: Error + 'static>(
        &self,
        selected: usize,
        action: &mut precision_wire_model::LocalModelAction<'_, Member::Error>,
        visitor: &mut impl FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, Visitor>,
    ) -> MemberReplayOutcome<A::Error, Member::Error, Visitor, C> {
        let Some(position) = self.positions.get(selected) else {
            return Ok(None);
        };
        self.document
            .with_member_model_action::<Member, Visitor>(
                position,
                self.context.depth(),
                action,
                visitor,
            )
            .map(Some)
    }
}

/// Consumer of the members located in a verified root.
type MembersConsumer<'consume, 'source, 'workspace, 'resources, A, Context, const N: usize> =
    dyn FnMut(
            &CanonicalStoredMembers<
                '_,
                'source,
                'workspace,
                'resources,
                A,
                N,
                std::convert::Infallible,
                Context,
            >,
        ) -> ControlFlow<()>
        + 'consume;

impl<
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    Root: SourceModel,
    C: Error + 'static,
> CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root, C>
{
    /// Original scoped account shared by validation, replay and identity consumers.
    #[must_use]
    pub const fn memory(&self) -> &'workspace ScopedMemory<'resources, A> {
        self.document.memory
    }

    /// Exact bytes proved to be the scoped canonical identity of this row.
    #[must_use]
    pub const fn identity_bytes(&self) -> &'source [u8] {
        self.document.bytes
    }

    /// Locates a member in the proved representation under the original account and checkpoint.
    ///
    /// # Errors
    /// Original source replay, checkpoint or admission refusal.
    pub fn object_member_span(
        &self,
        path: &[&str],
    ) -> SourceFlow<Option<std::ops::Range<usize>>, A::Error, C> {
        self.document.object_member_span(path)
    }

    /// Visits the original source structure of the already verified row.
    ///
    /// The consumer can inspect names and positions without reconstructing the model.
    ///
    /// # Errors
    /// Original scoped source replay or admission refusal.
    pub fn project_source(
        &self,
        visitor: &mut dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()>,
    ) -> Result<Projection, super::SourceError<A::Error, std::convert::Infallible, C>> {
        project_verified_source(&self.document, visitor)
    }

    /// Reopens the proved model under its original source account.
    ///
    /// # Errors
    /// Original replay, model or consumer refusal.
    pub fn replay<Visitor: Error + 'static>(
        &self,
        visitor: &mut impl FnMut(&SourceContext<'_>, &dyn WireValue) -> Result<ControlFlow<()>, Visitor>,
    ) -> Result<Projection, ModelSourceError<A::Error, Root::Error, Visitor, C>> {
        self.document.with_model_context::<Root, Visitor>(visitor)
    }
}

impl<'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized, Root: SourceModel>
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>
{
    /// Locates requested members in the original verified source and lends them after the scan.
    ///
    /// Requested names are returned in their supplied slots. Missing names, including on a
    /// non-object root, have no position. The scan does not reopen the typed root.
    ///
    /// # Errors
    /// Original scoped source replay or admission refusal.
    pub fn with_source_members<const N: usize>(
        &self,
        names: &[&str; N],
        visitor: &mut dyn FnMut(
            &CanonicalStoredMembers<'_, 'source, 'workspace, 'resources, A, N>,
        ) -> ControlFlow<()>,
    ) -> Result<Projection, super::SourceError<A::Error, std::convert::Infallible>> {
        self.with_source_member_context(names, visitor)
    }

    fn with_source_member_context<const N: usize, Context: StoredFieldsContext>(
        &self,
        names: &[&str; N],
        visitor: &mut MembersConsumer<'_, 'source, 'workspace, 'resources, A, Context, N>,
    ) -> Result<Projection, super::SourceError<A::Error, std::convert::Infallible>> {
        use super::SourceError;
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let bytes = precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<
                    CanonicalStoredMembers<
                        '_,
                        'source,
                        'workspace,
                        'resources,
                        A,
                        N,
                        std::convert::Infallible,
                        Context,
                    >,
                >(),
                size_of::<StoredPositions<N>>(),
                size_of::<Option<ProjectionError>>(),
                size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>(),
                size_of::<(
                    &SourceContext<'_>,
                    &[&str; N],
                    &mut StoredPositions<N>,
                    &mut Option<ProjectionError>,
                )>(),
                size_of::<(
                    &SourceContext<'_>,
                    precision_wire_model::WireText<'_>,
                    precision_wire_model::SourceOccurrence<'_>,
                )>(),
                size_of::<Result<ControlFlow<(), bool>, ProjectionError>>(),
                size_of::<Result<Projection, SourceError<A::Error, std::convert::Infallible>>>(),
            ],
        )
        .map_err(SourceError::from)?;
        let frame = self.memory().reserve(bytes);
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        let locating = frame.map_err(|source| SourceError::Admission {
            offset: self.document.span().start,
            source,
        })?;
        let mut positions = StoredPositions::empty();
        let mut failure = None;
        let scanned = self.project_source(&mut |context, node| {
            let SourceNode::Object(object) = node else {
                return ControlFlow::Continue(());
            };
            object.visit_member_occurrences(&mut |name, member| {
                for (slot, expected) in names.iter().enumerate() {
                    if positions.get(slot).is_some() {
                        continue;
                    }
                    match name.try_equals_in(expected, context) {
                        Ok(ControlFlow::Continue(true)) => {
                            positions.set(slot, Some(member.position()));
                        }
                        Ok(ControlFlow::Continue(false)) => {}
                        Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
                        Err(source) => {
                            failure = Some(source);
                            return ControlFlow::Break(());
                        }
                    }
                }
                ControlFlow::Continue(())
            })
        });
        if let Some(source) = failure {
            return Err(SourceError::from(source));
        }
        if scanned? == Projection::Stopped {
            return Ok(Projection::Stopped);
        }
        let delivered = visitor(&CanonicalStoredMembers {
            document: &self.document,
            positions: &positions,
            context: Context::canonical_root(),
        });
        drop(locating);
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(Projection::Stopped);
        }
        Ok(delivered.into())
    }
}

fn project_verified_source<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    visitor: &mut dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()>,
) -> Result<Projection, super::SourceError<A::Error, std::convert::Infallible, C>> {
    use super::SourceError;

    type SourceVisitor = dyn FnMut(&SourceContext<'_>, SourceNode<'_>) -> ControlFlow<()>;
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<Option<ProjectionError>>(),
            size_of::<(&mut Option<ProjectionError>, &mut SourceVisitor)>(),
            size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>(),
            size_of::<Result<Projection, SourceError<A::Error, std::convert::Infallible, C>>>(),
        ],
    )
    .map_err(SourceError::from)?;
    let frame = document.memory.reserve(bytes);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(Projection::Stopped);
    }
    let _frame = frame.map_err(|source| SourceError::Admission {
        offset: document.span().start,
        source,
    })?;
    let mut failure = None;
    let projected = document.project(&mut |context, node| {
        verified_source_checkpoint(context, &mut failure)?;
        visitor(context, node)?;
        verified_source_checkpoint(context, &mut failure)
    })?;
    match failure {
        Some(source) => Err(SourceError::from(source)),
        None => Ok(projected),
    }
}

fn verified_source_checkpoint(
    context: &SourceContext<'_>,
    failure: &mut Option<ProjectionError>,
) -> ControlFlow<()> {
    context.checkpoint().unwrap_or_else(|source| {
        *failure = Some(source);
        ControlFlow::Break(())
    })
}

/// Validates `bytes` as the canonical spelling of a `Root` in `mode`.
///
/// The stages run in a fixed order and stop at the first refusal: the whole document is validated first (so a
/// malformed byte anywhere is reported as malformed, never as a spelling difference), then the root's source model
/// projects it, then the canonical emission is compared with `bytes` as it is produced, and the comparison must
/// consume every stored byte.
/// A surrounding typed stop returns `ControlFlow::Break` before a verdict.
///
/// # Errors
///
/// [`StoredRootError::Source`] for a document the grammar refuses or a scratch the resource owner refuses,
/// [`StoredRootError::ReplaySource`] for source failure during model replay,
/// [`StoredRootError::Model`] for a document the root refuses, [`StoredRootError::Emission`] for a value the
/// canonical emission cannot write, and [`StoredRootError::NotCanonical`] for a valid value stored in another
/// spelling.
pub fn validate_stored_root<Root: SourceModel, A: ResourceAdmission + ?Sized>(
    bytes: &[u8],
    mode: EmissionMode,
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<()>, StoredRootError<A::Error, Root::Error>> {
    open_stored_root::<Root, A>(bytes, mode, memory).map(|outcome| outcome.map_continue(drop))
}

/// Opens the immutable canonical row after its complete typed validation has finished.
///
/// # Errors
/// Original document, model, emission or canonical comparison refusal.
pub fn open_stored_root<'source, 'workspace, 'resources, Root, A>(
    bytes: &'source [u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'resources, A>,
) -> StoredRootFlow<
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
    A::Error,
    Root::Error,
>
where
    Root: SourceModel,
    A: ResourceAdmission + ?Sized,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(|source| StoredRootError::Source {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let document = SourceDocument::parse(bytes, memory)
        .map_err(|source| StoredRootError::Source { source })?;
    validate_document::<Root, A>(document, mode)
}

fn validate_document<'source, 'workspace, 'resources, Root, A>(
    document: SourceDocument<'source, 'workspace, 'resources, A>,
    mode: EmissionMode,
) -> StoredRootFlow<
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
    A::Error,
    Root::Error,
>
where
    Root: SourceModel,
    A: ResourceAdmission + ?Sized,
{
    let mut compare = CompareSink::new(document.bytes);
    // TODO: Admit the model visitor and returned verdict before constructing the callback.
    let projected =
        document.with_model::<Root, EmissionError>(&mut stored_root_visitor((mode, &mut compare)));
    Ok(
        finish_stored_projection(projected, compare)?.map_continue(|()| CanonicalStoredRoot {
            document,
            root: PhantomData,
        }),
    )
}

fn finish_stored_projection<A: Error + 'static, Domain: Error + 'static>(
    projected: Result<Projection, ModelSourceError<A, Domain, EmissionError>>,
    compare: CompareSink<'_>,
) -> Result<ControlFlow<()>, StoredRootError<A, Domain>> {
    match projected {
        Ok(Projection::Completed) => compare
            .finish()
            .map(|()| ControlFlow::Continue(()))
            .map_err(|_| StoredRootError::NotCanonical),
        Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
        Err(ModelSourceError::Source { source }) => Err(StoredRootError::ReplaySource { source }),
        Err(ModelSourceError::Domain { source }) => Err(StoredRootError::Model { source }),
        Err(ModelSourceError::Visitor {
            source: EmissionError::Mismatch,
        }) => Err(StoredRootError::NotCanonical),
        Err(ModelSourceError::Visitor {
            source: EmissionError::Stopped,
        }) => match precision_wire_model::projection_checkpoint() {
            Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
            Ok(ControlFlow::Continue(())) => Err(StoredRootError::Emission {
                source: EmissionError::Stopped,
            }),
            Err(source) => Err(StoredRootError::ReplaySource {
                source: source.into(),
            }),
        },
        Err(ModelSourceError::Visitor { source }) => Err(StoredRootError::Emission { source }),
    }
}

/// Validates a stored root using the original source and emission checkpoint.
///
/// # Errors
/// Original lexical, model, admission, checkpoint, emission or canonicality refusal.
pub fn validate_stored_root_checked<Root, A, C>(
    bytes: &[u8],
    mode: EmissionMode,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), C>,
) -> Result<ControlFlow<()>, StoredRootError<A::Error, Root::Error, C>>
where
    Root: SourceModel,
    A: ResourceAdmission + ?Sized,
    C: std::error::Error + 'static,
{
    open_stored_root_checked::<Root, A, C>(bytes, mode, memory, checkpoint)
        .map(|outcome| outcome.map_continue(drop))
}

/// Opens a canonical row with the original checkpoint retained for subsequent source access.
///
/// # Errors
/// Original lexical, model, admission, checkpoint, emission or canonicality refusal.
pub fn open_stored_root_checked<'source, 'workspace, 'resources, Root, A, C>(
    bytes: &'source [u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'resources, A>,
    checkpoint: &'workspace dyn Fn() -> Result<(), C>,
) -> StoredRootFlow<
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root, C>,
    A::Error,
    Root::Error,
    C,
>
where
    Root: SourceModel,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let ControlFlow::Continue(document) = SourceDocument::parse_checked(bytes, memory, checkpoint)
        .map_err(|source| StoredRootError::Source { source })?
    else {
        return Ok(ControlFlow::Break(()));
    };
    validate_document_checked::<Root, A, C>(document, mode, checkpoint)
}

fn validate_document_checked<'source, 'workspace, 'resources, Root, A, C>(
    document: SourceDocument<'source, 'workspace, 'resources, A, C>,
    mode: EmissionMode,
    checkpoint: &dyn Fn() -> Result<(), C>,
) -> StoredRootFlow<
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root, C>,
    A::Error,
    Root::Error,
    C,
>
where
    Root: SourceModel,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let bytes = document.bytes;
    let memory = document.memory;
    if precision_wire_model::projection_checkpoint()
        .map_err(|source| StoredRootError::CheckedEmission {
            source: super::CheckedEmissionError::Projection(source),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let checked = checkpoint();
    if precision_wire_model::projection_checkpoint()
        .map_err(|source| StoredRootError::CheckedEmission {
            source: super::CheckedEmissionError::Projection(source),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    checked.map_err(|source| StoredRootError::CheckedEmission {
        source: super::CheckedEmissionError::Checkpoint(source),
    })?;
    let mut compare = CompareSink::new(bytes);
    // TODO: Admit visitor construction and the model entry attempt before creating the callback.
    let mut visit = checked_stored_root_visitor((mode, &mut compare, memory, checkpoint));
    let mut frame = 0_u64;
    for bytes in [
        size_of::<CompareSink<'_>>(),
        size_of::<precision_resource_bounds::MemoryReservation<'_, '_, A>>(),
        size_of::<
            Result<
                Projection,
                ModelSourceError<
                    A::Error,
                    Root::Error,
                    super::CheckedEmissionError<A::Error, C>,
                    C,
                >,
            >,
        >(),
        size_of_val(&visit),
    ] {
        frame = memory
            .checked_bytes(frame, bytes as u64)
            .map_err(|source| StoredRootError::CheckedEmission {
                source: super::CheckedEmissionError::Admission(source),
            })?;
    }
    let _frame = memory
        .reserve(frame)
        .map_err(|source| StoredRootError::CheckedEmission {
            source: super::CheckedEmissionError::Admission(source),
        })?;
    let projected =
        document.with_model_context::<Root, super::CheckedEmissionError<A::Error, C>>(&mut visit);
    drop(visit);
    match projected {
        Ok(Projection::Completed) => compare
            .finish()
            .map(|()| {
                ControlFlow::Continue(CanonicalStoredRoot {
                    document,
                    root: PhantomData,
                })
            })
            .map_err(|_| StoredRootError::NotCanonical),
        Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
        Err(ModelSourceError::Source { source }) => Err(StoredRootError::ReplaySource { source }),
        Err(ModelSourceError::Domain { source }) => Err(StoredRootError::Model { source }),
        Err(ModelSourceError::Visitor {
            source: super::CheckedEmissionError::Emission(EmissionError::Mismatch),
        }) => Err(StoredRootError::NotCanonical),
        Err(ModelSourceError::Visitor { source }) => {
            Err(StoredRootError::CheckedEmission { source })
        }
    }
}

type StoredRootVisitorState<'visit, 'expected> = (EmissionMode, &'visit mut CompareSink<'expected>);

fn stored_root_visitor<'visit, 'expected: 'visit>(
    (mode, compare): StoredRootVisitorState<'visit, 'expected>,
) -> impl FnMut(&dyn precision_wire_model::WireValue) -> Result<ControlFlow<()>, EmissionError> + 'visit
{
    move |value| {
        emit_scoped(value, mode, compare)?;
        Ok(ControlFlow::Continue(()))
    }
}

/// Whether one emitted value lets the replay go on, or the refusal of its emission.
type EmissionStep<Admission, C> =
    Result<ControlFlow<()>, super::CheckedEmissionError<Admission, C>>;

fn checked_stored_root_visitor<'visit, 'expected: 'visit, 'resources: 'visit, A, C>(
    (mode, compare, memory, checkpoint): (
        EmissionMode,
        &'visit mut CompareSink<'expected>,
        &'visit ScopedMemory<'resources, A>,
        &'visit dyn Fn() -> Result<(), C>,
    ),
) -> impl FnMut(&SourceContext<'_>, &dyn WireValue) -> EmissionStep<A::Error, C> + 'visit
where
    A: ResourceAdmission + ?Sized,
    C: std::error::Error + 'static,
{
    move |context, value| {
        super::emission::emit_scoped_checked_with_context(
            value,
            mode,
            compare,
            memory,
            &mut || checkpoint(),
            Some(*context),
        )
    }
}

/// Native stack, in bytes, that holds the deepest accepted case of any stored root in the build profile.
///
/// A caller whose own frames and this size fit its thread stack has stack for [`validate_stored_root`].
/// The deepest case is the validation of a stored claim.
/// The gate of the crate completes it on a thread of this size, with a refusal, an unwinding consumer,
/// the drop of the deepest value and discarded content nested far beyond any schema.
/// With debug assertions, it overflows a thread of 640 KiB and completes on one of 704 KiB,
/// measured on x86-64 Windows, which reserves a stack in steps of 64 KiB.
/// It is not a limit on any input, and nothing in the product reads it as one.
#[cfg(debug_assertions)]
pub const STORED_ROOT_STACK_BYTES: usize = 704 * 1024;

/// Release counterpart: the deepest case overflows a thread of 192 KiB and completes on one of 256 KiB.
#[cfg(not(debug_assertions))]
pub const STORED_ROOT_STACK_BYTES: usize = 256 * 1024;

#[cfg(test)]
mod tests {
    use std::{cell::Cell, convert::Infallible};

    use precision_resource_bounds::{
        DiagnosticContinuation, DiagnosticReservations, LiveMemoryReservation, ResourceBound,
        ResourceBoundError, ResourceBounds, RunAttestation,
    };

    use super::*;
    use crate::SourceError;

    #[derive(
        Debug,
        serde::Serialize,
        precision_wire_model_derive::WireModel,
        precision_wire_model_derive::WireSource,
    )]
    #[serde(deny_unknown_fields)]
    #[wire(view = MemberFixtureView)]
    #[wire_source(error = MemberFixtureSourceError)]
    struct MemberFixture {
        count: u64,
        nullable: Option<u64>,
        rows: Vec<u8>,
    }

    #[test]
    fn selected_members_reopen_original_offsets_without_the_parent_projection() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let bytes = crate::encode_record(&MemberFixture {
            count: 512,
            nullable: None,
            rows: vec![1, 2],
        })
        .unwrap();
        let ControlFlow::Continue(row) =
            open_stored_root::<MemberFixture, _>(&bytes, EmissionMode::Record, &memory).unwrap()
        else {
            panic!("canonical fixture stopped");
        };
        let visited = row
            .with_source_members(
                &["rows", "nullable", "count", "missing", "count"],
                &mut |members| {
                    assert!(std::ptr::eq(members.memory(), &raw const memory));
                    assert_eq!(members.is_null(0), Some(false));
                    assert_eq!(members.is_null(1), Some(true));
                    assert_eq!(members.is_null(3), None);
                    assert_eq!(members.positions.get(2), members.positions.get(4));
                    let start = members.positions.get(2).unwrap().value();
                    assert!(bytes[start..].starts_with(b"512"));
                    assert!(matches!(
                        members.replay::<u8, Infallible>(2, &mut |_, _| {
                            panic!("wrong member model must refuse")
                        }),
                        Err(ModelSourceError::Domain { .. })
                    ));
                    let count = members
                        .replay::<u64, Infallible>(4, &mut |_, value| {
                            Ok(precision_wire_model::visit_child(value, &mut |node| {
                                assert!(matches!(
                                    node,
                                    precision_wire_model::WireNode::Unsigned(512)
                                ));
                                ControlFlow::Continue(())
                            }))
                        })
                        .unwrap();
                    assert_eq!(count, Some(Projection::Completed));
                    let nested = members
                        .replay::<Vec<u8>, Infallible>(0, &mut |_, value| {
                            Ok(precision_wire_model::visit_child(value, &mut |node| {
                                let precision_wire_model::WireNode::Sequence(sequence) = node
                                else {
                                    panic!("verified array");
                                };
                                let mut values = Vec::new();
                                sequence.visit_elements(&mut |element| {
                                    let precision_wire_model::WireNode::Unsigned(value) = element
                                    else {
                                        panic!("verified integer");
                                    };
                                    values.push(value);
                                    ControlFlow::Continue(())
                                })?;
                                assert_eq!(values, [1, 2]);
                                ControlFlow::Continue(())
                            }))
                        })
                        .unwrap();
                    assert_eq!(nested, Some(Projection::Completed));
                    ControlFlow::Continue(())
                },
            )
            .unwrap();
        assert_eq!(visited, Projection::Completed);
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn verified_empty_source_checks_the_original_account_before_and_after_the_consumer() {
        struct Admission {
            bounds: ResourceBounds,
            stopped: Cell<bool>,
        }

        impl ResourceAdmission for Admission {
            type Error = ResourceBoundError;

            type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;
            fn resource_refusal(&self, source: ResourceBoundError) -> Self::Error {
                source
            }

            fn check(&self, bound: ResourceBound, attempted: u64) -> Result<(), Self::Error> {
                self.bounds.check(bound, attempted)
            }

            fn checked_total(
                &self,
                bound: ResourceBound,
                current: u64,
                additional: u64,
            ) -> Result<u64, Self::Error> {
                self.bounds.checked_total(bound, current, additional)
            }

            fn admit_source_scratch(
                &self,
                current: u64,
                additional: u64,
                registration: &mut Option<LiveMemoryReservation>,
            ) -> Result<(), Self::Error> {
                self.admit_live_memory(current, additional, registration)
            }

            fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
                Some(if self.stopped.get() {
                    Err(ResourceBoundError::LimitReached {
                        bound: ResourceBound::PassMemory,
                        limit: 41,
                        attempted: 42,
                    })
                } else {
                    Ok(())
                })
            }

            fn prepare_diagnostic_retention(
                &self,
                reservations: DiagnosticReservations<'_, '_>,
                resume: &mut DiagnosticContinuation<'_>,
            ) -> Result<(), Self::Error> {
                reservations.continue_live(resume);
                Ok(())
            }
        }

        fn assert_original_refusal(
            outcome: &Result<Projection, SourceError<ResourceBoundError, Infallible>>,
        ) {
            assert!(
                matches!(
                    outcome,
                    Err(SourceError::Admission {
                        offset: 0,
                        source: ResourceBoundError::LimitReached {
                            bound: ResourceBound::PassMemory,
                            limit: 41,
                            attempted: 42,
                        },
                    })
                ),
                "{outcome:?}"
            );
        }

        let admission = Admission {
            bounds: ResourceBounds::default(),
            stopped: Cell::new(false),
        };
        let memory = ScopedMemory::new(&admission);
        let sibling = memory.reserve(32).unwrap();
        let ControlFlow::Continue(row) =
            open_stored_root::<RunAttestation, _>(b"{}", EmissionMode::Record, &memory).unwrap()
        else {
            panic!("empty attestation stopped during canonical verification");
        };
        admission.stopped.set(true);
        assert_original_refusal(&row.project_source(&mut |_, _| panic!("consumer ran after stop")));
        assert_eq!(memory.retained_bytes(), 32);

        admission.stopped.set(false);
        assert_original_refusal(&row.project_source(&mut |_, source| {
            assert!(matches!(source, SourceNode::Object(_)));
            admission.stopped.set(true);
            ControlFlow::Continue(())
        }));
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
