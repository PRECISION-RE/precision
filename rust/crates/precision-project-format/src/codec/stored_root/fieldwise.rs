use crate::codec::stored_root::StoredMemberContext;

use std::{convert::Infallible, error::Error, marker::PhantomData, ops::ControlFlow};

use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{
    Projection, ProjectionError, SourceModel, SourcePosition, projection_checkpoint,
};

use super::declared_object::FieldwiseLayout;
use super::member_literal::StoredLiteralReplay;
use super::positions::{
    CompactStoredPositions, DeclaredPositions, FieldwisePositions, InspectedTerminalPositions,
    ModelCompactLayout, ObservedStoredPositions, ObservedTerminalFields, PositionSlots,
    RequestedPositions, SelectedObservedPositions, SelectedReplayPositions,
};
use super::value::{
    checkpoint, checkpoint_declared_layout_in, checkpoint_reply_bytes, declared_positions_into,
    declared_selection_reply_bytes, source_checkpoint_at, source_checkpoint_support_at,
};
use super::{
    CanonicalStoredMembers, CanonicalStoredObject, CanonicalStoredRoot, CompareSink, EmissionError,
    EmissionMode, ModelSourceError, SourceDocument, StoredLastMemberValidation,
    StoredMemberValidation, StoredRootError, StoredTerminalMemberValidation,
    finish_stored_projection, validate_document,
};
use crate::codec::emission::{declared_member_workspace_bytes, emit_declared_member_name};
use crate::codec::source::ScannedSourceSpan;
use crate::codec::{EmissionSink, ScratchReservationError, SourceError, SourceEvent};

/// A verified object with the reservation that funds it.
type FundedObject<'source, 'workspace, 'resources, A, Root, const N: usize> = (
    CanonicalStoredObject<'source, 'workspace, 'resources, A, Root, N>,
    MemoryReservation<'workspace, 'resources, A>,
);

/// A verified root with the reservation that funds it and the output of its inspection.
type FundedRoot<'source, 'workspace, 'resources, A, Root, Output> = (
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
    MemoryReservation<'workspace, 'resources, A>,
    Output,
);

/// A verified root with the output of its inspection.
type ReadRoot<'source, 'workspace, 'resources, A, Root, Output> = (
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
    Output,
);

/// Exact scalar spellings usable in an ordered, fixed stored object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredScalar {
    /// An unquoted nonnegative integer in the exact JSON integer range.
    UnsignedNumber,
    /// A quoted decimal u64 without a sign or leading zeroes.
    DecimalString,
    /// A quoted lowercase SHA-256 digest.
    Sha256,
}

/// Canonical spellings proved by an observed record's completed fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[doc(hidden)]
pub enum ObservedRecordField {
    /// Canonical exact JSON integer.
    Unsigned,
    /// Lowercase SHA-256 digest, optionally null.
    Sha256 { nullable: bool },
    /// The field's declared scalar object, optionally null.
    ScalarObject { nullable: bool },
}

/// Exact canonical record layout ending with an observed declared object.
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct ObservedRecordLayout {
    /// Every field before the terminal object, in canonical order.
    pub fields: &'static [ObservedRecordField],
    /// Exact terminal field spellings following its first literal and identity bounds.
    pub tail: &'static [super::StoredMemberLiteral],
}

/// Root slots used by an inspection after the complete observed record is proved.
#[doc(hidden)]
pub trait StoredInspectionFields {
    /// Whether the inspector accesses only the last four root positions
    /// after a complete proof. They must include the terminal object.
    const USES_ONLY_ROOT_TAIL: bool = false;

    /// Root positions used by typed replay after the compact grammar proof.
    /// An implementation using this path needs no scalar layout receipts.
    const COMPACT_REPLAY_MEMBERS: &'static [usize] = &[];

    /// Member order requested by the inspector's compact replay.
    const COMPACT_REPLAY_NAMES: &'static [&'static str] = &[];

    /// The inspector moves the selected terminal receipt into its own result.
    const TAKES_TERMINAL_RECEIPT: bool = false;
}

impl StoredInspectionFields for () {}

/// Accounting for the result slot while replay delivers a selected layout.
#[derive(Clone, Copy, Debug, Default)]
#[doc(hidden)]
pub struct StoredInspectionReply<const N: usize>(usize);

impl<const N: usize> StoredInspectionReply<N> {
    // Rust storage can occupy at most isize::MAX bytes. Keep the receipt
    // flag in the same word that the opening already admits for the count.
    const TERMINAL_BIT: usize = isize::MAX as usize + 1;
    const TERMINAL_BYTES: usize = size_of::<ObservedTerminalFields<N>>();

    fn new(vacant_bytes: usize, terminal_transferred: bool) -> Self {
        let vacant_bytes = vacant_bytes.min(isize::MAX as usize);
        Self(
            vacant_bytes
                | if terminal_transferred {
                    Self::TERMINAL_BIT
                } else {
                    0
                },
        )
    }

    /// Unoccupied bytes in the original result, available before its write.
    #[must_use]
    pub fn vacant_bytes(self) -> usize {
        self.0 & !Self::TERMINAL_BIT
    }

    /// Limits use of the original result to the portion the inspector borrows.
    #[must_use]
    pub fn limit_vacant_bytes(self, limit: usize) -> Self {
        Self((self.0 & Self::TERMINAL_BIT) | self.vacant_bytes().min(limit))
    }

    /// Bytes already debited to the current grant for the live terminal receipt.
    #[must_use]
    pub fn transferred_terminal_bytes(self) -> usize {
        if self.0 & Self::TERMINAL_BIT != 0 {
            Self::TERMINAL_BYTES
        } else {
            0
        }
    }

    /// Width of one transferred terminal receipt for this inspection.
    #[doc(hidden)]
    #[must_use]
    pub const fn terminal_receipt_bytes() -> usize {
        Self::TERMINAL_BYTES
    }

    /// Capacity of the empty measurement destination after its guard loan.
    #[doc(hidden)]
    #[must_use]
    pub const fn measurement_vacancy<Destination, const TRANSFERRED: bool>() -> usize {
        let terminal = if TRANSFERRED { Self::TERMINAL_BYTES } else { 0 };
        size_of::<Destination>().saturating_sub(size_of::<&mut ()>() + terminal)
    }
}

/// A stored object whose declared fields can be validated and emitted independently.
///
/// Each complete object with these decoded names in this order must have the same acceptance
/// and canonical output as its `SourceModel` implementation. Members are listed in ascending
/// UTF-16 name order and the model emits every declared member.
pub trait StoredObjectModel<const N: usize>: SourceModel {
    /// Complete canonical member names, in emitted order.
    const MEMBERS: [&'static str; N];

    /// Exact scalar layouts for which the complete compact object suffices as proof.
    ///
    /// A model opting in accepts every value of these spellings, with these member names,
    /// in both emission modes. The complete declaration is used for other spellings.
    const FIXED_SCALARS: Option<&'static [StoredScalar; N]> = None;

    /// Positions, names and scalar forms of nested objects proved during the layout replay.
    ///
    /// Each member projection uses the matching fixed-scalar declaration.
    /// Other spellings still use the model's ordinary projection.
    const COMPACT_SCALAR_MEMBERS: &'static [(
        usize,
        &'static [&'static str],
        &'static [StoredScalar],
    )] = &[];

    /// A child whose exact ordered field names can be observed by the original grammar.
    /// The original selector still checks each token and validates each field.
    const COMPACT_DECLARED_MEMBER: Option<(usize, &'static [&'static str])> = None;

    /// A positively checked first field of that exact child on its original token.
    ///
    /// The child accepts the literal as its first field in both emission modes.
    /// Unknown or unadmitted spellings keep the child's ordinary typed validation.
    const COMPACT_DECLARED_FIRST_LITERAL: Option<super::StoredFirstText> = None;

    /// A positive byte proof for the complete record, including the observed terminal object.
    /// The member declaration must produce exactly these spellings in Record mode.
    #[doc(hidden)]
    const OBSERVED_RECORD_LAYOUT: Option<ObservedRecordLayout> = None;

    /// The observed literals for the prefix prove each declared field model
    /// and the root's layout predicate. The terminal model still validates.
    #[doc(hidden)]
    const OBSERVED_PREFIX_PROVES_FIELDS: bool = false;

    /// The observed first literal, identity bounds and terminal readers prove
    /// the complete declared child model and its layout predicate.
    #[doc(hidden)]
    const OBSERVED_DECLARED_TERMINAL_PROVES_LAYOUT: bool = false;

    /// Declared identity bounds immediately after the child's proved first literal.
    /// Other declarations and unproved spellings retain typed member validation.
    const OBSERVED_SECOND_IDENTITY_BOUNDS: bool = false;

    /// Allows the complete observed spelling to establish this terminal layout.
    ///
    /// The ordinary layout predicate must accept every proved spelling.
    /// The first literal and every declared reader must prove their model.
    const OBSERVED_TERMINAL_PROVES_LAYOUT: bool = false;

    /// Consecutive complete canonical literals immediately after the observed identity bounds.
    /// Each member must use its corresponding literal reader in ordinary validation.
    const OBSERVED_LITERALS: &'static [super::StoredMemberLiteral] = &[];

    /// Whether the declaration projects its prefix and validates the last member on the original frame.
    ///
    /// Prefix members use ordinary projection without emission. The last member
    /// has a separate validation for observed and ordinary positions.
    const VALIDATES_TERMINAL_MEMBER: bool = false;

    /// Exact member spellings that together prove a complete nested value in both emission modes.
    ///
    /// The layout must include every emitted field. Misses keep the original typed validation.
    const MEMBER_LITERALS: Option<&'static [super::StoredMemberLiteral; N]> = None;

    /// An optional prefix that selects the literal layout before reserving its parser.
    const MEMBER_LITERAL_PREFIX: &'static [u8] = b"{";

    /// Whether the located layout belongs to this declaration.
    ///
    /// A tagged declaration can require a literal before interpreting the other fields. A
    /// rejected layout uses the ordinary complete model.
    ///
    /// # Errors
    /// The source or admission refusal of a declaration that reads its members to answer.
    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        _: &CanonicalStoredMembers<'_, '_, '_, '_, A, N>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        Ok(ControlFlow::Continue(true))
    }

    /// Validates a member, optionally writing only its canonical value.
    ///
    /// A scalar may use its ordinary source model. A compound member may visit its
    /// children independently after establishing its declared layout in the same document.
    ///
    /// # Errors
    /// Original source, model or sink refusal.
    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, N>,
        index: usize,
        emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>>;

    /// Validates a member under the enclosing model's admitted reply.
    ///
    /// # Errors
    /// Original source, model, or replay refusal.
    fn validate_member<A: ResourceAdmission + ?Sized>(
        validation: &mut StoredMemberValidation<'_, '_, '_, '_, '_, A, Self::Error, N>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        Self::project_member(validation.members(), validation.index(), None)
    }

    /// Validates the last member using its original ordinary positions.
    ///
    /// # Errors
    /// Original source, model or replay refusal.
    fn validate_last_member<A: ResourceAdmission + ?Sized>(
        validation: StoredLastMemberValidation<'_, '_, '_, '_, '_, A, Self::Error, N>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        Self::project_member(validation.members, N - 1, None)
    }

    /// Validates the exact observed terminal object on the original frame.
    ///
    /// Only declarations opting in supply an operation that accepts this complete layout.
    ///
    /// # Errors
    /// The original source, model, replay or admission refusal.
    fn validate_observed_terminal_member<A: ResourceAdmission + ?Sized>(
        _: StoredTerminalMemberValidation<'_, '_, '_, '_, A, Self::Error>,
    ) -> Result<Option<Projection>, ModelSourceError<A::Error, Self::Error, EmissionError>> {
        Ok(None)
    }
}

macro_rules! stored_members {
    ($root:ty, $error:ident, $count:literal; $(prefix $prefix:expr;)? $(literals $literals:expr;)? $(
        $index:literal: $name:literal => $project:ident $(::<$model:ty $(, $fields:literal)?>)? => $variant:ident
    ),+ $(,)?) => {
        impl $crate::StoredObjectModel<$count> for $root {
            const MEMBERS: [&'static str; $count] = [$($name),+];
            $(const MEMBER_LITERAL_PREFIX: &'static [u8] = $prefix;)?
            $(const MEMBER_LITERALS: Option<&'static [$crate::StoredMemberLiteral; $count]> = Some($literals);)?

            fn project_member<A: precision_resource_bounds::ResourceAdmission + ?Sized>(
                members: &$crate::CanonicalStoredMembers<'_, '_, '_, '_, A, $count>,
                index: usize,
                emission: super::nested::Emission<'_>,
            ) -> super::nested::Projected<A::Error, Self::Error> {
                use precision_wire_model::{CollectionSourceError, ModelProjectionError, ObjectModelError};
                match index {
                    $($index => members.$project$(::<$model $(, $fields)?>)?(index, emission)
                        .map_err(|failure| failure.map_domain(|source| {
                            ObjectModelError::Members(CollectionSourceError::Element {
                                index,
                                source: $error::$variant {
                                    source: Box::new(ModelProjectionError::Domain { source }),
                                },
                            })
                        })),
                    )+
                    _ => Ok(None),
                }
            }
        }
    };
}
use super::StoredRootFlow;
use crate::codec::source::ModelFlow;
pub(super) use stored_members;

/// Opens a canonical object using its independent field declaration on the complete ordered layout.
///
/// The original grammar first verifies the complete span. Replaying its tokens locates the
/// ordered members. The model validates each member before canonical comparison. Other layouts
/// use the ordinary whole-model entry.
///
/// # Errors
/// Original lexical, source, model, emission or canonical comparison refusal.
pub fn open_stored_object<'source, 'workspace, 'resources, Root, A, const N: usize>(
    bytes: &'source [u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'resources, A>,
) -> StoredRootFlow<
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
    A::Error,
    Root::Error,
>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    Ok(open_stored_object_prepared::<Root, A, N, _, false>(
        bytes,
        mode,
        memory,
        None,
        KeepStoredLayout(false),
        None,
    )?
    .map_continue(CanonicalStoredObject::into_root))
}

/// Opens a canonical object with positions for a subsequent projection of the same row.
///
/// Layouts that need complete-model validation still use the ordinary member replay.
///
/// # Errors
/// Original lexical, source, model, emission or canonical comparison refusal.
pub fn open_stored_object_with_members<'source, 'workspace, 'resources, Root, A, const N: usize>(
    bytes: &'source [u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'resources, A>,
) -> StoredRootFlow<
    CanonicalStoredObject<'source, 'workspace, 'resources, A, Root, N>,
    A::Error,
    Root::Error,
>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    open_stored_object_prepared::<Root, A, N, _, false>(
        bytes,
        mode,
        memory,
        None,
        KeepStoredLayout(true),
        None,
    )
}

/// Opens a canonical object and charges its root to the caller's grant when the scan completes.
///
/// The successful result returns the original grant with the canonical root.
///
/// # Errors
/// Original scan, admission, model or canonical comparison refusal.
pub fn open_stored_object_with_members_in<
    'source,
    'workspace,
    'resources,
    Root,
    A,
    const N: usize,
>(
    bytes: &'source [u8],
    mode: EmissionMode,
    mut root: MemoryReservation<'workspace, 'resources, A>,
) -> StoredRootFlow<FundedObject<'source, 'workspace, 'resources, A, Root, N>, A::Error, Root::Error>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    let opened = open_stored_object_prepared::<Root, A, N, _, false>(
        bytes,
        mode,
        root.workspace(),
        Some(&mut root),
        KeepStoredLayout(true),
        None,
    )?;
    Ok(opened.map_continue(|row| (row, root)))
}

/// Receives declared members of an already verified object.
pub type StoredMemberVisitor<'call, 'source, 'workspace, 'resources, A, const N: usize> =
    dyn FnMut(
            &super::CanonicalStoredRootMembers<'_, 'source, 'workspace, 'resources, A, N>,
        ) -> ControlFlow<()>
        + 'call;

/// Lends the verified members once and preserves the source refusal from their replay.
pub type StoredMemberReplay<'call, 'source, 'workspace, 'resources, A, const N: usize> =
    dyn FnMut(
            &mut StoredMemberVisitor<'_, 'source, 'workspace, 'resources, A, N>,
        )
            -> Result<Projection, SourceError<<A as ResourceAdmission>::Error, Infallible>>
        + 'call;

/// Inspects the members after grammar, model, and canonical spelling have all been verified.
///
/// The inspector uses the original root reservation. It may lend the members once
/// in the requested name order.
/// The returned root remains available for hashing after the member positions retire.
///
/// # Errors
/// Original grammar, model, or canonical comparison refusal.
pub fn inspect_stored_object_in<'source, 'workspace, 'resources, Root, A, const N: usize, Output>(
    bytes: &'source [u8],
    mode: EmissionMode,
    root: MemoryReservation<'workspace, 'resources, A>,
    names: &[&str; N],
    inspect: impl FnOnce(
        &mut MemoryReservation<'workspace, 'resources, A>,
        &mut StoredMemberReplay<'_, 'source, 'workspace, 'resources, A, N>,
    ) -> Output,
) -> StoredRootFlow<
    FundedRoot<'source, 'workspace, 'resources, A, Root, Output>,
    A::Error,
    Root::Error,
>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    inspect_stored_object_observing_in::<Root, A, N, Output>(
        bytes, mode, root, names, None, inspect,
    )
}

/// Collects exact top-level value positions while the original grammar validates the document.
#[derive(Debug)]
struct DeclaredRootObservation<Positions, const N: usize> {
    positions: Positions,
    next: u16,
    object: bool,
    matching: bool,
}

impl<Positions: FieldwisePositions<N>, const N: usize> DeclaredRootObservation<Positions, N> {
    fn new() -> Self {
        Self {
            positions: Positions::empty(),
            next: 0,
            object: false,
            matching: true,
        }
    }

    #[expect(
        clippy::expect_used,
        reason = "a compact document bounds its member count"
    )]
    fn observe(&mut self, source: &[u8], names: &[&str; N], event: &SourceEvent<'_>) {
        use crate::codec::SourceKind;

        if event.depth == 0 {
            self.object |= matches!(event.token, justjson::parser::Token::Object);
        }
        if !self.object || !self.matching {
            return;
        }
        self.positions
            .observe_declared_member(source, self.next, event);
        if event.depth == 1 && event.member_name {
            let literal = source
                .get(event.span.clone())
                .and_then(|token| token.strip_prefix(b"\"")?.strip_suffix(b"\""));
            self.matching = names
                .get(usize::from(self.next))
                .is_some_and(|name| literal == Some(name.as_bytes()));
            return;
        }
        let top_value = event.depth == 1
            && matches!(
                SourceKind::from(&event.token),
                SourceKind::Null
                    | SourceKind::Boolean
                    | SourceKind::Number
                    | SourceKind::String
                    | SourceKind::Array
                    | SourceKind::Object
            );
        if top_value {
            self.positions.set(
                usize::from(self.next),
                Some(SourcePosition::new(event.span.start)),
            );
        }
        self.positions
            .observe_grammar_literal(source, self.next, event, top_value);
        if top_value {
            // Only the compact document path observes members. Its entire
            // source fits this width and every member consumes source bytes.
            self.next = self
                .next
                .checked_add(1)
                .expect("a compact document bounds its member count");
        }
    }

    fn complete(&self) -> bool {
        self.object && self.matching && usize::from(self.next) == N
    }
}

#[cfg(test)]
mod declared_member_tests;

#[derive(Debug)]
enum ObservationPhase<const N: usize, Root> {
    Empty,
    Funded([u8; size_of::<usize>()]),
    Active(DeclaredRootObservation<ObservedStoredPositions<N, ModelCompactLayout<Root, N>>, N>),
}

/// Compact coordinate storage that can occupy a caller's pending result slot during inspection.
#[doc(hidden)]
#[derive(Debug)]
pub struct StoredObjectObservation<const N: usize, Root> {
    phase: ObservationPhase<N, Root>,
}

impl<const N: usize, Root: StoredObjectModel<N>> Default for StoredObjectObservation<N, Root> {
    fn default() -> Self {
        Self {
            phase: ObservationPhase::Empty,
        }
    }
}

/// An observation borrowing the original reservation for its pending reply.
#[doc(hidden)]
#[derive(Debug)]
pub struct StoredObjectObservationLoan<
    'loan,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    const N: usize,
    Root,
> {
    observation: &'loan mut StoredObjectObservation<N, Root>,
    reservation: &'loan MemoryReservation<'workspace, 'resources, A>,
}

impl<const N: usize, Root> StoredObjectObservation<N, Root> {
    /// Uses capacity in a reply that stays empty until inspection finishes.
    ///
    /// The borrowed reservation keeps the observation and the spare bytes
    /// admitted throughout the inspection.
    #[must_use]
    pub fn in_pending_result<'loan, 'workspace, 'resources, A: ResourceAdmission + ?Sized>(
        &'loan mut self,
        pending_result_bytes: usize,
        reservation: &'loan MemoryReservation<'workspace, 'resources, A>,
    ) -> Option<StoredObjectObservationLoan<'loan, 'workspace, 'resources, A, N, Root>> {
        let spare_reply_bytes = pending_result_bytes.checked_sub(size_of::<Self>())?;
        if pending_result_bytes as u64 > reservation.retained_bytes() {
            return None;
        }
        // The capacity is consumed before any coordinate occupies this slot.
        self.phase = ObservationPhase::Funded(spare_reply_bytes.to_ne_bytes());
        Some(StoredObjectObservationLoan {
            observation: self,
            reservation,
        })
    }
}

/// Inspects a checked object while optionally reusing an admitted empty result for its coordinates.
///
/// The caller owns the observation until the inspection returns. Its reservation covers
/// the compact observation even while the original grammar is active.
///
/// # Errors
/// Original grammar, model, checkpoint, or canonical comparison refusal.
#[doc(hidden)]
pub fn inspect_stored_object_observing_in<
    'source,
    'workspace,
    'resources,
    Root,
    A,
    const N: usize,
    Output,
>(
    bytes: &'source [u8],
    mode: EmissionMode,
    root: MemoryReservation<'workspace, 'resources, A>,
    names: &[&str; N],
    observation: Option<StoredObjectObservationLoan<'_, 'workspace, 'resources, A, N, Root>>,
    inspect: impl FnOnce(
        &mut MemoryReservation<'workspace, 'resources, A>,
        &mut StoredMemberReplay<'_, 'source, 'workspace, 'resources, A, N>,
    ) -> Output,
) -> StoredRootFlow<
    FundedRoot<'source, 'workspace, 'resources, A, Root, Output>,
    A::Error,
    Root::Error,
>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    inspect_stored_object_observed::<Root, A, (), N, Output, false>(
        bytes,
        mode,
        root,
        names,
        observation,
        |grant, replay, _| inspect(grant, replay),
    )
}

/// Inspects an object whose original root grant also owns the opening capture.
///
/// The caller charges its moved `Option<StoredObjectObservationLoan>` on
/// `root`. The inspection releases that exact capture once scanning consumes
/// it. The separate pending result continues to own the observed positions.
/// After selection, the callback receives any admitted space in that pending
/// result that the coordinates do not occupy. If it accepts the terminal
/// receipt, the transferred debit on its grant is reported separately.
/// Replay may use that empty reply during its original layout admission.
/// If it covers a machine word, the pending result admits the callback's
/// incoming spare count until the callback moves it to its own reservation.
///
/// # Errors
/// Original grammar, model, admission, checkpoint, or comparison refusal.
#[doc(hidden)]
pub fn inspect_stored_object_with_admitted_observation_in<
    'source,
    'workspace,
    'resources,
    Root,
    A,
    Selection,
    const N: usize,
    Output,
>(
    bytes: &'source [u8],
    mode: EmissionMode,
    root: MemoryReservation<'workspace, 'resources, A>,
    names: &[&str; N],
    observation: Option<StoredObjectObservationLoan<'_, 'workspace, 'resources, A, N, Root>>,
    inspect: impl FnOnce(
        &mut MemoryReservation<'workspace, 'resources, A>,
        &mut StoredMemberReplay<'_, 'source, 'workspace, 'resources, A, N>,
        StoredInspectionReply<N>,
    ) -> Output,
) -> StoredRootFlow<
    FundedRoot<'source, 'workspace, 'resources, A, Root, Output>,
    A::Error,
    Root::Error,
>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    Selection: StoredInspectionFields,
{
    inspect_stored_object_observed::<Root, A, Selection, N, Output, true>(
        bytes,
        mode,
        root,
        names,
        observation,
        inspect,
    )
}

fn inspect_stored_object_observed<
    'source,
    'workspace,
    'resources,
    Root,
    A,
    Selection,
    const N: usize,
    Output,
    const ADMITTED_OPEN: bool,
>(
    bytes: &'source [u8],
    mode: EmissionMode,
    mut root: MemoryReservation<'workspace, 'resources, A>,
    names: &[&str; N],
    observation: Option<StoredObjectObservationLoan<'_, 'workspace, 'resources, A, N, Root>>,
    inspect: impl FnOnce(
        &mut MemoryReservation<'workspace, 'resources, A>,
        &mut StoredMemberReplay<'_, 'source, 'workspace, 'resources, A, N>,
        StoredInspectionReply<N>,
    ) -> Output,
) -> StoredRootFlow<
    FundedRoot<'source, 'workspace, 'resources, A, Root, Output>,
    A::Error,
    Root::Error,
>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    Selection: StoredInspectionFields,
{
    let memory = root.workspace();
    let opened = open_stored_object_prepared::<Root, A, N, _, ADMITTED_OPEN>(
        bytes,
        mode,
        memory,
        Some(&mut root),
        InspectStoredLayout::<_, Selection, N, ADMITTED_OPEN> {
            names,
            inspect,
            selection: PhantomData,
        },
        observation.filter(|loan| std::ptr::eq(memory, loan.reservation.workspace())),
    )?;
    Ok(opened.map_continue(|(row, result)| (row, root, result)))
}

/// A verified root or the original scanned coordinates awaiting their document slot.
trait StoredInspectionSource<'source, 'workspace, 'resources, Root, A>
where
    Root: SourceModel,
    A: ResourceAdmission + ?Sized,
{
    fn has_checkpoint(&self) -> bool;
    fn pending_document_bytes(&self) -> u64 {
        0
    }

    fn into_root(
        self,
        opening: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    ) -> StoredRootFlow<
        CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
        A::Error,
        Root::Error,
    >;
}

impl<'source, 'workspace, 'resources, Root, A>
    StoredInspectionSource<'source, 'workspace, 'resources, Root, A>
    for CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>
where
    Root: SourceModel,
    A: ResourceAdmission + ?Sized,
{
    fn has_checkpoint(&self) -> bool {
        self.document.checkpoint.is_some()
    }

    fn into_root(
        self,
        _: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    ) -> Result<ControlFlow<(), Self>, StoredRootError<A::Error, Root::Error>> {
        Ok(ControlFlow::Continue(self))
    }
}

trait CompleteStoredObject<'source, 'workspace, 'resources: 'workspace, Root, A, const N: usize>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized + 'resources,
{
    type Output;

    fn retains_terminal(&self) -> bool {
        false
    }

    fn complete<P: FieldwisePositions<N>, const LOANED: bool, const GUARD_IN_REPLY: bool>(
        self,
        source: impl StoredInspectionSource<'source, 'workspace, 'resources, Root, A>,
        layout: Option<(P, MemoryReservation<'workspace, 'resources, A>)>,
        grant: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
        spare_reply: usize,
        observed: Option<ObservedTerminalFields<N>>,
    ) -> StoredRootFlow<Self::Output, A::Error, Root::Error>;
}

#[expect(
    clippy::unreachable,
    reason = "the funded observation is active before the scan"
)]
fn open_stored_object_prepared<
    'source,
    'workspace,
    'resources,
    Root,
    A,
    const N: usize,
    Complete,
    const ADMITTED_OPEN: bool,
>(
    bytes: &'source [u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'resources, A>,
    root: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    completion: Complete,
    observation: Option<StoredObjectObservationLoan<'_, 'workspace, 'resources, A, N, Root>>,
) -> StoredRootFlow<Complete::Output, A::Error, Root::Error>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    Complete: CompleteStoredObject<'source, 'workspace, 'resources, Root, A, N>,
{
    if projection_checkpoint()
        .map_err(|source| StoredRootError::Source {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let capture = size_of::<Option<StoredObjectObservationLoan<'_, '_, '_, A, N, Root>>>() as u64;
    if ADMITTED_OPEN
        && root
            .as_ref()
            .is_none_or(|root| root.retained_bytes() < capture)
    {
        return Err(StoredRootError::ReplaySource {
            source: SourceError::UnreportedTypedFailure,
        });
    }
    if !super::in_canonical_order(&Root::MEMBERS) {
        return open_unordered_object::<Root, A, N, _, ADMITTED_OPEN>(
            bytes, mode, memory, root, completion,
        );
    }
    if CompactStoredPositions::<N>::supports_extent(bytes.len()) {
        if let Some(loan) = observation {
            let ObservationPhase::Funded(spare) = loan.observation.phase else {
                return Err(StoredRootError::ReplaySource {
                    source: SourceError::UnreportedTypedFailure,
                });
            };
            loan.observation.phase = ObservationPhase::Active(DeclaredRootObservation::new());
            let ObservationPhase::Active(layout) = &mut loan.observation.phase else {
                unreachable!("the funded observation is active before scanning");
            };
            let observed = Some((layout, usize::from_ne_bytes(spare)));
            if ADMITTED_OPEN && memory.admission().live_memory_admission_is_passive() {
                return open_with_declared_positions::<
                    Root,
                    A,
                    ObservedStoredPositions<N, ModelCompactLayout<Root, N>>,
                    N,
                    _,
                    LayoutInOpeningGrant,
                    true,
                    true,
                    true,
                >(bytes, memory, mode, root, completion, observed);
            }
            open_with_declared_positions::<
                Root,
                A,
                ObservedStoredPositions<N, ModelCompactLayout<Root, N>>,
                N,
                _,
                MemoryReservation<'_, '_, A>,
                true,
                ADMITTED_OPEN,
                false,
            >(bytes, memory, mode, root, completion, observed)
        } else {
            open_with_declared_positions::<
                Root,
                A,
                CompactStoredPositions<N>,
                N,
                _,
                MemoryReservation<'_, '_, A>,
                false,
                ADMITTED_OPEN,
                false,
            >(bytes, memory, mode, root, completion, None)
        }
    } else {
        open_with_declared_positions::<
            Root,
            A,
            super::StoredPositions<N>,
            N,
            _,
            MemoryReservation<'_, '_, A>,
            false,
            ADMITTED_OPEN,
            false,
        >(bytes, memory, mode, root, completion, None)
    }
}

fn open_unordered_object<
    'source,
    'workspace,
    'resources,
    Root,
    A,
    const N: usize,
    Complete,
    const ADMITTED_OPEN: bool,
>(
    bytes: &'source [u8],
    mode: EmissionMode,
    memory: &'workspace ScopedMemory<'resources, A>,
    mut root: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    completion: Complete,
) -> StoredRootFlow<Complete::Output, A::Error, Root::Error>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    Complete: CompleteStoredObject<'source, 'workspace, 'resources, Root, A, N>,
{
    let ControlFlow::Continue((document, ())) = SourceDocument::parse_after_scan(
        bytes,
        memory,
        ((), |(), _| {}),
        |_, _, span: &std::ops::Range<usize>, ()| {
            admit_stored_root::<Root, A>(
                root.as_deref_mut(),
                span.start,
                size_of::<CanonicalStoredRoot<'_, '_, '_, A, Root>>() as u64,
            )
        },
        |source| StoredRootError::Source { source },
    )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if retire_open_capture::<Root, A, N, ADMITTED_OPEN>(root.as_deref_mut(), 0)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let ControlFlow::Continue(verified) = validate_document::<Root, A>(document, mode)? else {
        return Ok(ControlFlow::Break(()));
    };
    completion.complete::<CompactStoredPositions<N>, false, false>(verified, None, root, 0, None)
}

fn admit_stored_root<Root: SourceModel, A: ResourceAdmission + ?Sized>(
    root: Option<&mut MemoryReservation<'_, '_, A>>,
    offset: usize,
    bytes: u64,
) -> Result<ControlFlow<()>, StoredRootError<A::Error, Root::Error>> {
    let Some(root) = root else {
        return Ok(ControlFlow::Continue(()));
    };
    let source_error = |source: precision_wire_model::ProjectionError| StoredRootError::Source {
        source: source.into(),
    };
    if projection_checkpoint().map_err(source_error)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let admitted = root.grow(bytes);
    if projection_checkpoint().map_err(source_error)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| StoredRootError::Source {
        source: SourceError::Admission { offset, source },
    })?;
    Ok(ControlFlow::Continue(()))
}

struct ScannedStoredSource<'source, Span> {
    bytes: &'source [u8],
    span: Span,
    deferred: bool,
}

impl<'source, Span: ScannedSourceSpan> ScannedStoredSource<'source, Span> {
    const fn document_delta<A: ResourceAdmission + ?Sized>() -> u64 {
        size_of::<SourceDocument<'source, '_, '_, A>>().saturating_sub(size_of::<Self>()) as u64
    }

    fn into_document<'workspace, 'resources, A: ResourceAdmission + ?Sized>(
        self,
        memory: &'workspace ScopedMemory<'resources, A>,
    ) -> SourceDocument<'source, 'workspace, 'resources, A> {
        let Self { bytes, span, .. } = self;
        let range = span.range();
        drop(span);
        SourceDocument::from_scanned_span(bytes, memory, range)
    }

    fn restore<A: ResourceAdmission + ?Sized, Domain: Error + 'static>(
        document: SourceDocument<'source, '_, '_, A>,
        deferred: bool,
    ) -> Result<Self, StoredRootError<A::Error, Domain>> {
        let (bytes, span) = document.into_scanned_parts();
        let span = Span::from_range(span).ok_or_else(missing_layout_grant::<A, Domain>)?;
        Ok(Self {
            bytes,
            span,
            deferred,
        })
    }

    fn finish<'workspace, 'resources, Root: SourceModel, A: ResourceAdmission + ?Sized>(
        self,
        memory: &'workspace ScopedMemory<'resources, A>,
        grant: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    ) -> StoredRootFlow<SourceDocument<'source, 'workspace, 'resources, A>, A::Error, Root::Error>
    {
        if self.deferred {
            let grant = grant.ok_or_else(missing_layout_grant::<A, Root::Error>)?;
            if admit_stored_root::<Root, A>(
                Some(grant),
                self.span.start(),
                Self::document_delta::<A>(),
            )?
            .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(self.into_document(memory)))
    }

    fn with_document<
        'workspace,
        'resources,
        Root: SourceModel,
        A: ResourceAdmission + ?Sized,
        T,
    >(
        self,
        frame: &mut MemoryReservation<'workspace, 'resources, A>,
        operation: impl FnOnce(
            &SourceDocument<'source, 'workspace, 'resources, A>,
            &mut MemoryReservation<'workspace, 'resources, A>,
        )
            -> Result<ControlFlow<(), T>, StoredRootError<A::Error, Root::Error>>,
    ) -> StoredRootFlow<(Self, T), A::Error, Root::Error> {
        if self.deferred {
            return self.materialize_for_operation::<Root, A, T, true>(frame, operation);
        }
        self.materialize_for_operation::<Root, A, T, false>(frame, operation)
    }

    fn materialize_for_operation<
        'workspace,
        'resources,
        Root: SourceModel,
        A: ResourceAdmission + ?Sized,
        T,
        const DEFERRED: bool,
    >(
        self,
        frame: &mut MemoryReservation<'workspace, 'resources, A>,
        operation: impl FnOnce(
            &SourceDocument<'source, 'workspace, 'resources, A>,
            &mut MemoryReservation<'workspace, 'resources, A>,
        )
            -> Result<ControlFlow<(), T>, StoredRootError<A::Error, Root::Error>>,
    ) -> StoredRootFlow<(Self, T), A::Error, Root::Error> {
        let ControlFlow::Continue(document) =
            self.finish::<Root, A>(frame.workspace(), Some(&mut *frame))?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let projected = operation(&document, frame);
        let restored = Self::restore::<A, Root::Error>(document, DEFERRED);
        if DEFERRED {
            let released = frame.shrink(Self::document_delta::<A>());
            debug_assert!(released);
        }
        let projected = projected?;
        let restored = restored?;
        Ok(projected.map_continue(|projected| (restored, projected)))
    }
}

fn retire_open_capture<Root, A, const N: usize, const ADMITTED_OPEN: bool>(
    root: Option<&mut MemoryReservation<'_, '_, A>>,
    already_retired: usize,
) -> Result<ControlFlow<()>, StoredRootError<A::Error, Root::Error>>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    if !ADMITTED_OPEN {
        return Ok(ControlFlow::Continue(()));
    }
    let missing = || StoredRootError::ReplaySource {
        source: SourceError::UnreportedTypedFailure,
    };
    let root = root.ok_or_else(missing)?;
    let capture = size_of::<Option<StoredObjectObservationLoan<'_, '_, '_, A, N, Root>>>();
    if !root.shrink((capture - already_retired) as u64) {
        return Err(missing());
    }
    projection_checkpoint().map_err(|source| StoredRootError::ReplaySource {
        source: source.into(),
    })
}

const fn observation_capture_handoff_bytes<Root, A: ResourceAdmission + ?Sized, const N: usize>()
-> usize {
    size_of::<Option<StoredObjectObservationLoan<'_, '_, '_, A, N, Root>>>()
        - size_of::<usize>()
        - size_of::<bool>()
}

fn reserve_selection_frame<
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    ModelError: Error + 'static,
>(
    memory: &'workspace ScopedMemory<'resources, A>,
    bytes: u64,
    offset: usize,
) -> Result<
    ControlFlow<(), MemoryReservation<'workspace, 'resources, A>>,
    StoredRootError<A::Error, ModelError>,
> {
    let admitted = memory.reserve(bytes);
    if projection_checkpoint()
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    admitted
        .map(ControlFlow::Continue)
        .map_err(|source| StoredRootError::ReplaySource {
            source: SourceError::Admission { offset, source },
        })
}

type LayoutSelection<Frame, A, Domain> =
    Result<ControlFlow<(), Frame>, StoredRootError<<A as ResourceAdmission>::Error, Domain>>;

fn missing_layout_grant<A, Domain>() -> StoredRootError<A::Error, Domain>
where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
{
    StoredRootError::ReplaySource {
        source: SourceError::UnreportedTypedFailure,
    }
}

trait DeclaredLayoutGrant<'workspace, 'resources: 'workspace, A: ResourceAdmission + ?Sized>:
    Sized
{
    fn select<Domain: Error + 'static>(
        memory: &'workspace ScopedMemory<'resources, A>,
        opening: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
        bytes: u64,
        offset: usize,
    ) -> LayoutSelection<Self, A, Domain>;

    fn as_owned_mut(&mut self) -> Option<&mut MemoryReservation<'workspace, 'resources, A>>;
    fn into_owned(self) -> Option<MemoryReservation<'workspace, 'resources, A>>;
}

impl<'workspace, 'resources: 'workspace, A: ResourceAdmission + ?Sized>
    DeclaredLayoutGrant<'workspace, 'resources, A>
    for MemoryReservation<'workspace, 'resources, A>
{
    fn select<Domain: Error + 'static>(
        memory: &'workspace ScopedMemory<'resources, A>,
        _: Option<&mut Self>,
        bytes: u64,
        offset: usize,
    ) -> LayoutSelection<Self, A, Domain> {
        reserve_selection_frame::<A, Domain>(memory, bytes, offset)
    }

    fn as_owned_mut(&mut self) -> Option<&mut Self> {
        Some(self)
    }
    fn into_owned(self) -> Option<Self> {
        Some(self)
    }
}

/// The passive selector has no separately owned guard in its prepared reply.
struct LayoutInOpeningGrant;

impl<'workspace, 'resources: 'workspace, A: ResourceAdmission + ?Sized>
    DeclaredLayoutGrant<'workspace, 'resources, A> for LayoutInOpeningGrant
{
    fn select<Domain: Error + 'static>(
        _: &'workspace ScopedMemory<'resources, A>,
        opening: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
        bytes: u64,
        offset: usize,
    ) -> LayoutSelection<Self, A, Domain> {
        let frame = opening.ok_or_else(missing_layout_grant::<A, Domain>)?;
        admit_member_phase::<A, Domain>(frame, bytes, offset)
            .map(|flow| flow.map_continue(|()| Self))
    }

    fn as_owned_mut(&mut self) -> Option<&mut MemoryReservation<'workspace, 'resources, A>> {
        None
    }
    fn into_owned(self) -> Option<MemoryReservation<'workspace, 'resources, A>> {
        None
    }
}

fn trim_opening_layout<A, Domain>(
    opening: &mut MemoryReservation<'_, '_, A>,
    baseline: u64,
) -> Result<(), StoredRootError<A::Error, Domain>>
where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
{
    let releasable = opening
        .retained_bytes()
        .checked_sub(baseline)
        .ok_or_else(missing_layout_grant::<A, Domain>)?;
    let released = opening.shrink(releasable);
    debug_assert!(released);
    Ok(())
}

fn transfer_opening_layout<'workspace, 'resources, A, const GUARD_IN_REPLY: bool>(
    opening: &mut MemoryReservation<'workspace, 'resources, A>,
    payload: u64,
    tracking: u64,
) -> Result<MemoryReservation<'workspace, 'resources, A>, A::Error>
where
    A: ResourceAdmission + ?Sized,
{
    let guard = if GUARD_IN_REPLY {
        0
    } else {
        size_of::<MemoryReservation<'_, '_, A>>() as u64
    };
    let transfer = opening.workspace().checked_bytes(payload, guard)?;
    // The original reply can carry the new guard through the whole replay.
    // Otherwise the opening admits that guard before it comes into existence.
    opening.grow(guard)?;
    let result = (|| {
        let mut frame = opening.workspace().reserve(0)?;
        frame.grow_from(opening, transfer, transfer)?;
        let released = frame.shrink(tracking);
        debug_assert!(released);
        Ok(frame)
    })();
    if result.is_err() {
        let released = opening.shrink(guard);
        debug_assert!(released);
    }
    result
}

#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
#[expect(
    clippy::expect_used,
    reason = "the proved prefix count is a declared member count"
)]
#[expect(
    clippy::indexing_slicing,
    reason = "the scanned span lies within the bytes it was scanned from"
)]
fn open_with_declared_positions<
    'source,
    'workspace,
    'resources,
    Root,
    A,
    P,
    const N: usize,
    Complete,
    Layout,
    const LOANED: bool,
    const ADMITTED_OPEN: bool,
    const EARLY_HANDOFF: bool,
>(
    bytes: &'source [u8],
    memory: &'workspace ScopedMemory<'resources, A>,
    mode: EmissionMode,
    mut root: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    completion: Complete,
    observation: Option<(&mut DeclaredRootObservation<P, N>, usize)>,
) -> StoredRootFlow<Complete::Output, A::Error, Root::Error>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    P: FieldwisePositions<N>,
    Layout: DeclaredLayoutGrant<'workspace, 'resources, A>,
    Complete: CompleteStoredObject<'source, 'workspace, 'resources, Root, A, N>,
{
    let span_bytes = size_of::<P::Scan>() as u64;
    let document_span_bytes = size_of::<std::ops::Range<usize>>() as u64;
    let (observation, reply_storage) = observation.map_or((None, 0), |(layout, available)| {
        if EARLY_HANDOFF && memory.admission().local_source_checkpoint_is_inert() {
            layout.positions.begin_grammar_literals(available);
        }
        (Some(layout), available)
    });
    debug_assert_eq!(LOANED, observation.is_some());
    // The passive snapshot can move its already admitted positions before
    // the selector takes a reply. The capture now covers the remaining
    // capacity and the layout verdict.
    debug_assert!(!EARLY_HANDOFF || (LOANED && ADMITTED_OPEN));
    let table = if LOANED { 0 } else { size_of::<P>() as u64 };
    // The member, projection, and final results transfer one verdict in
    // sequence. The layout's grant keeps that result admitted through return.
    let reply = stored_object_reply_bytes::<A, Root::Error>(P::OBSERVES_LITERALS);
    let position_tag = size_of::<Option<P>>() - size_of::<P>();
    let selection_reply = (declared_selection_reply_bytes::<A>() + size_of::<usize>())
        .max(position_tag)
        .saturating_sub(reply_storage);
    let layout_tracking = if EARLY_HANDOFF {
        size_of::<u64>()
    } else {
        size_of::<Layout>()
    };
    let workspace = precision_wire_model::checked_workspace_size(
        table,
        &[
            size_of::<CanonicalStoredMembers<'_, 'source, 'workspace, 'resources, A, N>>(),
            layout_tracking,
            reply.saturating_sub(reply_storage),
        ],
    )
    .map_err(|source| StoredRootError::ReplaySource {
        source: source.into(),
    })?;
    let ControlFlow::Continue((span, (positions, mut layout, compact, deferred))) =
        SourceDocument::scan_and_prepare(
            bytes,
            memory,
            (observation, |layout, event| {
                if let Some(layout) = layout.as_deref_mut() {
                    layout.observe(bytes, &Root::MEMBERS, event);
                }
            }),
            |bytes, memory, span: &P::Scan, observation| {
                let offset = span.start();
                let mut root = root.as_deref_mut();
                // The grammar has yielded a span. The rooted document does not
                // exist until the selector has returned its original verdict.
                let scanned =
                    size_of::<Option<&mut MemoryReservation<'_, '_, A>>>() as u64 + span_bytes;
                if admit_stored_root::<Root, A>(root.as_deref_mut(), offset, scanned)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                // Without an enclosing root reservation, this also owns the
                // widened span while the completed document is being constructed.
                let local_span = if root.is_some() {
                    0
                } else {
                    document_span_bytes
                };
                let selection_bytes = precision_wire_model::checked_workspace_size(
                    local_span,
                    &[
                        crate::codec::native_size(table),
                        size_of::<Layout>(),
                        selection_reply,
                    ],
                )
                .map_err(|source| StoredRootError::ReplaySource {
                    source: source.into(),
                })?;
                let take_positions = move || {
                    observation.map_or_else(
                        || (false, P::empty()),
                        |observation| {
                            (
                                observation.complete(),
                                std::mem::replace(&mut observation.positions, P::empty()),
                            )
                        },
                    )
                };
                let ((complete, mut positions), mut layout) = if EARLY_HANDOFF {
                    let positions = take_positions();
                    let retired = observation_capture_handoff_bytes::<Root, A, N>();
                    if root
                        .as_deref_mut()
                        .is_none_or(|root| !root.shrink(retired as u64))
                    {
                        return Err(missing_layout_grant::<A, Root::Error>());
                    }
                    let ControlFlow::Continue(layout) = Layout::select::<Root::Error>(
                        memory,
                        root.as_deref_mut(),
                        selection_bytes,
                        offset,
                    )?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    (positions, layout)
                } else {
                    let ControlFlow::Continue(layout) = Layout::select::<Root::Error>(
                        memory,
                        root.as_deref_mut(),
                        selection_bytes,
                        offset,
                    )?
                    else {
                        return Ok(ControlFlow::Break(()));
                    };
                    (take_positions(), layout)
                };
                let frame = layout
                    .as_owned_mut()
                    .or(root.as_deref_mut())
                    .ok_or_else(missing_layout_grant::<A, Root::Error>)?;
                if !complete {
                    positions.discard_declared_member_proof();
                }
                let supported = if complete {
                    let start =
                        u16::try_from(offset).map_err(|_| StoredRootError::ReplaySource {
                            source: SourceError::UnreportedTypedFailure,
                        })?;
                    // The original pending result also covers the selector's
                    // temporary state until the declared positions are returned.
                    let observer_state = if EARLY_HANDOFF {
                        size_of::<DeclaredRootObservation<P, N>>() - size_of::<P>()
                    } else {
                        0
                    };
                    let reply = selection_reply + reply_storage + observer_state;
                    checkpoint_declared_layout_in::<A, P, N, EARLY_HANDOFF>(
                        &bytes[span.range()],
                        start,
                        &mut positions,
                        reply,
                        frame,
                    )
                    .map(|flow| flow.map_continue(|()| true))
                } else {
                    declared_positions_into(
                        &bytes[span.range()],
                        offset,
                        &Root::MEMBERS,
                        &mut positions,
                        frame,
                    )
                };
                let ControlFlow::Continue(supported) =
                    supported.map_err(|source| StoredRootError::ReplaySource { source })?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                if complete && supported && memory.admission().shares_live_and_source_admission() {
                    // The selection verdict has finished. A positive fact can
                    // use its original unused reply before the document exists.
                    positions.prove_declared_first_literal(bytes, selection_reply + reply_storage);
                }
                // The selector consumed its typed reply. Only the coordinates and
                // the guard pass to the rooted document.
                let released = frame.shrink(selection_reply.saturating_sub(position_tag) as u64);
                debug_assert!(released);
                let compact = EARLY_HANDOFF
                    && supported
                    && Root::OBSERVED_PREFIX_PROVES_FIELDS
                    && mode == EmissionMode::Record
                    && memory.admission().local_source_checkpoint_is_inert()
                    && memory.admission().shares_live_and_source_admission()
                    && proved_prefix_replay_bytes::<A, Root::Error>() <= reply
                    && proves_prefix_with_terminal::<Root, P, N>(&positions, reply_storage)
                        .is_some();
                let full_document = size_of::<CanonicalStoredRoot<'_, '_, '_, A, Root>>() as u64;
                // A passive provider can report the extent without changing the
                // account. Keep the existing opening when its document fits.
                let deferred = compact
                    && memory
                        .retained_bytes()
                        .checked_add(full_document - scanned)
                        .and_then(|extent| memory.admission().check_pass_memory_extent(extent))
                        .is_some_and(|checked| checked.is_err());
                let positions = if supported {
                    Some(positions)
                } else {
                    drop(positions);
                    let released = frame.shrink(table);
                    debug_assert!(released);
                    None
                };
                let root_bytes = if deferred {
                    size_of::<ScannedStoredSource<'_, P::Scan>>() as u64
                } else {
                    full_document
                };
                if admit_stored_root::<Root, A>(root, offset, root_bytes - scanned)?.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                // A passive selection leaves only its verdict in the prepared
                // reply. The original opening grant still backs its live bytes.
                Ok(ControlFlow::Continue((
                    positions, layout, compact, deferred,
                )))
            },
            |source| StoredRootError::Source { source },
        )?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let retired = if EARLY_HANDOFF {
        observation_capture_handoff_bytes::<Root, A, N>()
    } else {
        0
    };
    if retire_open_capture::<Root, A, N, ADMITTED_OPEN>(root.as_deref_mut(), retired)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // The opening grant already binds the account used by the deferred source.
    let mut scanned_source = ScannedStoredSource {
        bytes,
        span,
        deferred,
    };
    let baseline = if EARLY_HANDOFF {
        let layout_bytes = selection_reply.min(position_tag) as u64;
        root.as_ref()
            .and_then(|root| root.retained_bytes().checked_sub(layout_bytes))
            .ok_or_else(missing_layout_grant::<A, Root::Error>)?
    } else {
        0
    };
    let Some(positions) = positions else {
        drop(layout);
        if EARLY_HANDOFF {
            let opening = root
                .as_deref_mut()
                .ok_or_else(missing_layout_grant::<A, Root::Error>)?;
            trim_opening_layout(opening, baseline)?;
        }
        let ControlFlow::Continue(document) =
            scanned_source.finish::<Root, A>(memory, root.as_deref_mut())?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(verified) = validate_document::<Root, A>(document, mode)? else {
            return Ok(ControlFlow::Break(()));
        };
        return completion.complete::<P, false, false>(verified, None, root, 0, None);
    };
    let retained_by_document = root.is_some();
    let frame = layout
        .as_owned_mut()
        .or(root.as_deref_mut())
        .ok_or_else(missing_layout_grant::<A, Root::Error>)?;
    if !retained_by_document {
        let released = frame.shrink(document_span_bytes);
        debug_assert!(released);
    }
    let observer_reply = size_of::<DeclaredRootObservation<P, N>>() - size_of::<P>();
    let projection_workspace = if compact {
        // The grammar positions remain live. Its consumed progress record
        // and the vacant reply are the only storage reused by the cursor.
        let view = size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, N>>();
        let tracked = if EARLY_HANDOFF {
            layout_tracking as u64
        } else {
            0
        };
        workspace
            .saturating_sub(
                view.saturating_add(observer_reply)
                    .saturating_sub(size_of::<bool>()) as u64,
            )
            .max(tracked)
    } else {
        workspace
    };
    let selection_bytes = frame
        .retained_bytes()
        .checked_sub(baseline)
        .ok_or_else(missing_layout_grant::<A, Root::Error>)?;
    if projection_workspace > selection_bytes {
        let admitted = frame.grow(projection_workspace - selection_bytes);
        if projection_checkpoint()
            .map_err(|source| StoredRootError::ReplaySource {
                source: source.into(),
            })?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(|source| StoredRootError::ReplaySource {
            source: SourceError::Admission {
                offset: scanned_source.span.start(),
                source,
            },
        })?;
    } else {
        let released = frame.shrink(selection_bytes - projection_workspace);
        debug_assert!(released);
    }
    if projection_checkpoint()
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let (rebuild_view, validation) = if compact {
        // The layout proof already bounded the prefix count and established
        // every member. The local checkpoint is inert, so only its enclosing
        // projection checks need to run here, in their original order.
        let count = u8::try_from(N - 1).expect("the proved prefix count fits in u8");
        let ControlFlow::Continue(()) =
            replay_proved_prefix(count).map_err(|source| StoredRootError::ReplaySource {
                source: source.into(),
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let proved = frame
            .workspace()
            .admission()
            .live_memory_admission_is_passive()
            && observed_terminal_location::<Root, P, N>(&positions)
                .and_then(|terminal| {
                    prove_compact_terminal::<Root, N>(scanned_source.bytes, terminal, reply)
                })
                .is_some();
        let projected = if proved {
            let start = positions
                .get(N - 1)
                .ok_or(StoredRootError::ReplaySource {
                    source: SourceError::UnreportedTypedFailure,
                })?
                .value();
            super::nested::finish_proved_terminal_at::<A, Root::Error>(
                frame.workspace(),
                start,
                frame,
                0,
                true,
            )
        } else {
            Ok(None)
        };
        let projected = match projected {
            Ok(None) => {
                let terminal = observed_terminal_location::<Root, P, N>(&positions).ok_or(
                    StoredRootError::ReplaySource {
                        source: SourceError::UnreportedTypedFailure,
                    },
                )?;
                let terminal_state =
                    size_of::<StoredTerminalMemberValidation<'_, '_, '_, '_, A, Root::Error>>();
                let ControlFlow::Continue((restored, projected)) = scanned_source
                    .with_document::<Root, A, _>(frame, |document, frame| {
                        let projected = Root::validate_observed_terminal_member(
                            StoredTerminalMemberValidation {
                                document,
                                frame,
                                span: (terminal.start, terminal.end),
                                first_literal_end: terminal.first_end,
                                retired: 0,
                                reply_bytes: reply.saturating_sub(terminal_state),
                                domain: PhantomData,
                            },
                        );
                        Ok(ControlFlow::Continue(projected))
                    })?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                scanned_source = restored;
                projected
            }
            verdict => verdict,
        };
        if finish_member_validation(projected)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        (true, 0)
    } else {
        let document = scanned_source.into_document(frame.workspace());
        let members = CanonicalStoredMembers {
            document: &document,
            positions: &positions,
            context: StoredMemberContext::new(1, false),
        };
        let ControlFlow::Continue(accepted) = Root::accepts_layout(&members)
            .map_err(|source| StoredRootError::ReplaySource { source })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if !accepted {
            drop(positions);
            drop(layout);
            if EARLY_HANDOFF {
                let opening = root
                    .as_deref_mut()
                    .ok_or_else(missing_layout_grant::<A, Root::Error>)?;
                trim_opening_layout(opening, baseline)?;
            }
            let ControlFlow::Continue(verified) = validate_document::<Root, A>(document, mode)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            return completion.complete::<P, false, false>(verified, None, root, 0, None);
        }
        let validated = if Root::VALIDATES_TERMINAL_MEMBER && N != 0 {
            if admit_member_phase::<A, Root::Error>(
                frame,
                terminal_validation_workspace::<Root, A, N>(),
                document.span().start,
            )?
            .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let mut index = 0;
            while index + 1 < N {
                if finish_member_validation(Root::project_member(&members, index, None))?.is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                index += 1;
            }
            let ControlFlow::Continue(rebuild_view) =
                validate_terminal_member::<Root, A, N>(members, frame)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            let validation = if rebuild_view {
                terminal_member_resident::<A>()
            } else {
                terminal_validation_workspace::<Root, A, N>()
            };
            (rebuild_view, validation)
        } else {
            let bytes =
                StoredMemberValidation::<'_, '_, '_, '_, '_, A, Root::Error, N>::workspace_bytes()
                    as u64;
            if admit_member_phase::<A, Root::Error>(frame, bytes, document.span().start)?.is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            if validate_members::<Root, A, N>(members, frame)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            (false, bytes)
        };
        scanned_source = ScannedStoredSource::restore::<A, Root::Error>(document, false)?;
        validated
    };
    let released = frame.shrink(validation);
    debug_assert!(released);
    if projection_checkpoint()
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let record = (rebuild_view
        && P::OBSERVES_LITERALS
        && mode == EmissionMode::Record
        && u16::try_from(scanned_source.bytes.len()).is_ok()
        && Root::OBSERVED_RECORD_LAYOUT.is_some()
        && Root::COMPACT_DECLARED_MEMBER.is_some()
        && frame
            .workspace()
            .admission()
            .local_source_checkpoint_is_inert())
    .then(|| completion.retains_terminal());
    // The checked prefix already owns its literal widths. The exact
    // empty-bounds tail needs only the pending reply before comparison.
    let mut empty_bounds = record.filter(|_| compact).and_then(|retain_terminal| {
        prove_observed_empty_bounds_record::<Root, P, N>(
            scanned_source.bytes,
            &positions,
            reply.checked_sub(size_of::<Option<bool>>())?,
            retain_terminal,
        )
    });
    let spare_coordinates = if matches!(empty_bounds, Some(EmptyBoundsRecord::Spelling { .. }))
        && record == Some(true)
        && frame
            .workspace()
            .admission()
            .live_memory_admission_is_passive()
    {
        empty_bounds_capture_admission::<Root, A, N>(frame, reply)
    } else {
        None
    };
    if matches!(empty_bounds, Some(EmptyBoundsRecord::Spelling { .. }))
        && record == Some(true)
        && spare_coordinates.is_none()
        && terminal_receipt_can_take_comparison::<Root, A, P, N>(frame, reply)
    {
        // A certified spelling can skip emission. When inspection can hold
        // the original coordinate receipt, it still needs that receipt.
        empty_bounds = None;
    }
    let observed = if let Some(proof) = empty_bounds {
        let check = || {
            projection_checkpoint().map_err(|source| StoredRootError::ReplaySource {
                source: source.into(),
            })
        };
        if check()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let captured = match (proof, spare_coordinates) {
            (EmptyBoundsRecord::Coordinates(fields), _) => Ok(Some(fields)),
            (EmptyBoundsRecord::Spelling { terminal_tail }, Some(additional)) => {
                capture_empty_bounds_coordinates::<Root, A, N>(
                    scanned_source.bytes,
                    terminal_tail,
                    frame,
                    additional,
                )
            }
            (EmptyBoundsRecord::Spelling { .. }, None) => Ok(None),
        };
        let ControlFlow::Continue(captured) =
            precision_wire_model::projection_checkpoint_after(captured).map_err(|source| {
                StoredRootError::ReplaySource {
                    source: source.into(),
                }
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        captured?
    } else {
        let ordinary_comparison =
            ordinary_comparison_workspace::<A, P, N>(rebuild_view).map_err(|source| {
                StoredRootError::ReplaySource {
                    source: source.into(),
                }
            })?;
        let (observed, comparison_admitted) = if let Some(retain_terminal) = record {
            let reply = stored_object_reply_bytes::<A, Root::Error>(P::OBSERVES_LITERALS);
            let phase = record_comparison_workspace::<Root, A, P, N>(
                frame,
                reply,
                ordinary_comparison,
                retain_terminal,
            )
            .map_err(|source| StoredRootError::ReplaySource {
                source: source.into(),
            })?;
            if admit_member_phase::<A, Root::Error>(
                frame,
                phase.admission,
                scanned_source.span.start(),
            )?
            .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let observed = prove_observed_record::<Root, P, N>(
                scanned_source.bytes,
                &positions,
                crate::codec::native_size(phase.proof),
                retain_terminal,
            );
            if observed.is_none() && !phase.covers_emission {
                let released = frame.shrink(phase.admission);
                debug_assert!(released);
            }
            (observed, phase.covers_emission)
        } else {
            (None, false)
        };
        if let Some(observed) = observed {
            if projection_checkpoint()
                .map_err(|source| StoredRootError::ReplaySource {
                    source: source.into(),
                })?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            observed
        } else {
            if !comparison_admitted
                && admit_member_phase::<A, Root::Error>(
                    frame,
                    ordinary_comparison,
                    scanned_source.span.start(),
                )?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let comparative =
                scanned_source.with_document::<Root, A, _>(frame, |document, _| {
                    compare_members::<Root, A, N>(
                        &CanonicalStoredMembers {
                            document,
                            positions: &positions,
                            context: StoredMemberContext::new(1, false),
                        },
                        mode,
                    )
                })?;
            let ControlFlow::Continue((restored, ())) = comparative else {
                drop(positions);
                drop(layout);
                if EARLY_HANDOFF {
                    let opening = root
                        .as_deref_mut()
                        .ok_or_else(missing_layout_grant::<A, Root::Error>)?;
                    trim_opening_layout(opening, baseline)?;
                }
                let _ =
                    projection_checkpoint().map_err(|source| StoredRootError::ReplaySource {
                        source: source.into(),
                    })?;
                return Ok(ControlFlow::Break(()));
            };
            scanned_source = restored;
            None
        }
    };
    #[expect(
        clippy::manual_let_else,
        reason = "the other arm funds a frame and is the larger of the two"
    )]
    let frame = if let Some(frame) = layout.into_owned() {
        frame
    } else {
        let opening = root
            .as_deref_mut()
            .ok_or_else(missing_layout_grant::<A, Root::Error>)?;
        let payload = opening
            .retained_bytes()
            .checked_sub(baseline)
            .ok_or_else(missing_layout_grant::<A, Root::Error>)?;
        // Comparison has finished and its cursor is gone. Keep only the
        // transfer counter, the original error reply, and the terminal
        // receipt if one was delivered. The caller still owns the positions.
        let terminal = if observed.is_some() {
            size_of_val(&observed)
        } else {
            size_of_val(&observed) - size_of::<ObservedTerminalFields<N>>()
        };
        let handoff = precision_wire_model::checked_workspace_size(
            layout_tracking as u64,
            &[reply.saturating_sub(reply_storage), terminal],
        )
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?;
        // Keep the inspection preparation covered when the comparison had
        // already funded it. Losing that capacity would add a checkpoint.
        let (layout, selecting) = if observed.is_some() {
            let resident = size_of::<(MemoryReservation<'_, '_, A>, ObservedTerminalFields<N>)>();
            let selecting =
                SelectedObservedPositions::<ModelCompactLayout<Root, N>, N>::proof_workspace::<P>();
            (
                size_of::<
                    Option<(
                        InspectedTerminalPositions<P, N>,
                        MemoryReservation<'_, '_, A>,
                    )>,
                >(),
                resident + selecting,
            )
        } else {
            let selecting =
                selected_replay_capacity::<Root, A, P, (), N>().saturating_sub(reply_storage);
            (
                size_of::<Option<(P, MemoryReservation<'_, '_, A>)>>(),
                selecting,
            )
        };
        let waiting = inspection_waiting_bytes::<Root, A, N>(
            layout,
            size_of::<P>(),
            Some(reply_storage),
            false,
            false,
        )
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?;
        let guard = size_of::<MemoryReservation<'_, '_, A>>() as u64;
        let waiting_before_transfer =
            waiting.max(selecting as u64).saturating_sub(guard) + layout_tracking as u64;
        let dead = payload.saturating_sub(handoff.max(waiting_before_transfer));
        let released = opening.shrink(dead);
        debug_assert!(released);
        let payload = payload - dead;
        let guard = size_of::<MemoryReservation<'_, '_, A>>();
        let transfer = (payload, layout_tracking as u64);
        // Keep the original reply capacity whenever it can fund its own
        // transfer. Use the loan only at a proved passive memory boundary.
        let needs_reply = compact
            && opening
                .workspace()
                .retained_bytes()
                .checked_add(guard as u64)
                .and_then(|extent| {
                    opening
                        .workspace()
                        .admission()
                        .check_pass_memory_extent(extent)
                })
                .is_some_and(|checked| checked.is_err());
        if needs_reply && opening.has_unregistered_debit() && reply_storage >= guard {
            return finish_transferred_layout::<Root, A, P, N, Complete, LOANED, true>(
                scanned_source,
                positions,
                opening,
                transfer,
                (reply_storage - guard, observed),
                completion,
            );
        }
        return finish_transferred_layout::<Root, A, P, N, Complete, LOANED, false>(
            scanned_source,
            positions,
            opening,
            transfer,
            (reply_storage, observed),
            completion,
        );
    };
    let ControlFlow::Continue(document) =
        scanned_source.finish::<Root, A>(frame.workspace(), root.as_deref_mut())?
    else {
        return Ok(ControlFlow::Break(()));
    };
    completion.complete::<P, LOANED, false>(
        CanonicalStoredRoot {
            document,
            root: PhantomData,
        },
        Some((positions, frame)),
        root,
        reply_storage,
        observed,
    )
}

fn finish_transferred_layout<
    'source,
    'workspace,
    'resources,
    Root,
    A,
    P,
    const N: usize,
    Complete,
    const LOANED: bool,
    const GUARD_IN_REPLY: bool,
>(
    source: ScannedStoredSource<'source, P::Scan>,
    positions: P,
    opening: &mut MemoryReservation<'workspace, 'resources, A>,
    (payload, tracking): (u64, u64),
    (vacant, observed): (usize, Option<ObservedTerminalFields<N>>),
    completion: Complete,
) -> StoredRootFlow<Complete::Output, A::Error, Root::Error>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    P: FieldwisePositions<N>,
    Complete: CompleteStoredObject<'source, 'workspace, 'resources, Root, A, N>,
{
    let frame = match transfer_opening_layout::<A, GUARD_IN_REPLY>(opening, payload, tracking) {
        Ok(frame) => frame,
        Err(cause) => {
            drop(positions);
            let released = opening.shrink(payload);
            debug_assert!(released);
            // A transfer refusal delivers at the original inspection checkpoint.
            if projection_checkpoint()
                .map_err(|source| StoredRootError::ReplaySource {
                    source: source.into(),
                })?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            return Err(StoredRootError::ReplaySource {
                source: SourceError::Admission {
                    offset: source.span.start(),
                    source: cause,
                },
            });
        }
    };
    // Keep the scanned coordinates while narrowing the layout when the
    // complete document cannot coexist with the handoff's preparation.
    if LOANED
        && source.deferred
        && opening.has_unregistered_debit()
        && opening
            .workspace()
            .admission()
            .local_source_checkpoint_is_inert()
        && opening
            .workspace()
            .retained_bytes()
            .checked_add(ScannedStoredSource::<P::Scan>::document_delta::<A>())
            .and_then(|extent| {
                opening
                    .workspace()
                    .admission()
                    .check_pass_memory_extent(extent)
            })
            .is_some_and(|checked| checked.is_err())
    {
        return completion.complete::<P, LOANED, GUARD_IN_REPLY>(
            source,
            Some((positions, frame)),
            Some(opening),
            vacant,
            observed,
        );
    }
    let ControlFlow::Continue(document) =
        source.finish::<Root, A>(frame.workspace(), Some(&mut *opening))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    completion.complete::<P, LOANED, GUARD_IN_REPLY>(
        CanonicalStoredRoot {
            document,
            root: PhantomData,
        },
        Some((positions, frame)),
        Some(opening),
        vacant,
        observed,
    )
}

impl<'source, 'workspace, 'resources, Root, A, Span>
    StoredInspectionSource<'source, 'workspace, 'resources, Root, A>
    for ScannedStoredSource<'source, Span>
where
    Root: SourceModel,
    A: ResourceAdmission + ?Sized,
    Span: ScannedSourceSpan,
{
    fn has_checkpoint(&self) -> bool {
        false
    }

    fn pending_document_bytes(&self) -> u64 {
        Self::document_delta::<A>()
    }

    fn into_root(
        self,
        opening: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
    ) -> Result<
        ControlFlow<(), CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>>,
        StoredRootError<A::Error, Root::Error>,
    > {
        let opening = opening.ok_or_else(missing_layout_grant::<A, Root::Error>)?;
        self.finish::<Root, A>(opening.workspace(), Some(opening))
            .map(|flow| {
                flow.map_continue(|document| CanonicalStoredRoot {
                    document,
                    root: PhantomData,
                })
            })
    }
}

struct KeepStoredLayout(bool);

impl<'source, 'workspace, 'resources: 'workspace, Root, A, const N: usize>
    CompleteStoredObject<'source, 'workspace, 'resources, Root, A, N> for KeepStoredLayout
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized + 'resources,
{
    type Output = CanonicalStoredObject<'source, 'workspace, 'resources, A, Root, N>;

    fn complete<P: FieldwisePositions<N>, const LOANED: bool, const GUARD_IN_REPLY: bool>(
        self,
        source: impl StoredInspectionSource<'source, 'workspace, 'resources, Root, A>,
        layout: Option<(P, MemoryReservation<'workspace, 'resources, A>)>,
        grant: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
        _: usize,
        _: Option<ObservedTerminalFields<N>>,
    ) -> Result<ControlFlow<(), Self::Output>, StoredRootError<A::Error, Root::Error>> {
        let ControlFlow::Continue(root) = source.into_root(grant)? else {
            return Ok(ControlFlow::Break(()));
        };
        let Some((positions, mut frame)) = layout else {
            return Ok(ControlFlow::Continue(CanonicalStoredObject {
                root,
                layout: None,
            }));
        };
        debug_assert!(
            !LOANED,
            "an owned layout cannot escape the inspected result loan"
        );
        let offset = root.document.span().start;
        if !self.0 {
            drop(positions);
            drop(frame);
            let checked =
                projection_checkpoint().map_err(|source| StoredRootError::ReplaySource {
                    source: source.into(),
                })?;
            return Ok(checked.map_continue(|()| CanonicalStoredObject { root, layout: None }));
        }
        let backing = P::backing_bytes().ok_or_else(|| StoredRootError::ReplaySource {
            source: SourceError::ScratchPreparation {
                offset,
                source: ScratchReservationError::Layout,
            },
        })? as u64;
        let retained_bytes = precision_wire_model::checked_workspace_size(
            backing,
            &[size_of::<FieldwiseLayout<'workspace, 'resources, A, N>>()],
        )
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?;
        // The wide table stays inline through layout selection and comparison.
        // Its exact backing is admitted before the successful proof is moved.
        let transfer = precision_wire_model::checked_workspace_size(
            backing,
            &[
                if backing == 0 { 0 } else { size_of::<P>() },
                size_of::<Result<DeclaredPositions<N>, triomphe::AllocError>>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        )
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?
        .max(retained_bytes);
        let additional = transfer.saturating_sub(frame.retained_bytes());
        if additional != 0
            && admit_member_phase::<A, Root::Error>(&mut frame, additional, offset)?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let positions =
            positions
                .into_declared()
                .map_err(|source| StoredRootError::ReplaySource {
                    source: SourceError::ScratchPreparation {
                        offset,
                        source: ScratchReservationError::Allocation(source),
                    },
                })?;
        let released = frame.shrink(frame.retained_bytes() - retained_bytes);
        debug_assert!(released);
        if projection_checkpoint()
            .map_err(|source| StoredRootError::ReplaySource {
                source: source.into(),
            })?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(CanonicalStoredObject {
            root,
            layout: Some(FieldwiseLayout {
                positions,
                reservation: frame,
            }),
        }))
    }
}

struct InspectStoredLayout<'names, Inspect, Selection, const N: usize, const ADMITTED_OPEN: bool> {
    names: &'names [&'names str; N],
    inspect: Inspect,
    selection: PhantomData<fn() -> Selection>,
}

impl<
    'source,
    'workspace,
    'resources: 'workspace,
    Root,
    A,
    const N: usize,
    Inspect,
    Selection,
    Output,
    const ADMITTED_OPEN: bool,
> CompleteStoredObject<'source, 'workspace, 'resources, Root, A, N>
    for InspectStoredLayout<'_, Inspect, Selection, N, ADMITTED_OPEN>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized + 'resources,
    Selection: StoredInspectionFields,
    Inspect: FnOnce(
        &mut MemoryReservation<'workspace, 'resources, A>,
        &mut StoredMemberReplay<'_, 'source, 'workspace, 'resources, A, N>,
        StoredInspectionReply<N>,
    ) -> Output,
{
    type Output = (
        CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
        Output,
    );

    fn retains_terminal(&self) -> bool {
        ADMITTED_OPEN
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one admission and the releases of its guards stay in one body, where their order reads"
    )]
    fn complete<P: FieldwisePositions<N>, const LOANED: bool, const GUARD_IN_REPLY: bool>(
        self,
        source: impl StoredInspectionSource<'source, 'workspace, 'resources, Root, A>,
        layout: Option<(P, MemoryReservation<'workspace, 'resources, A>)>,
        grant: Option<&mut MemoryReservation<'workspace, 'resources, A>>,
        spare_reply: usize,
        observed: Option<ObservedTerminalFields<N>>,
    ) -> Result<ControlFlow<(), Self::Output>, StoredRootError<A::Error, Root::Error>> {
        type Replay<R, Selection, const N: usize> =
            SelectedReplayPositions<ModelCompactLayout<R, N>, Selection, N>;
        let grant = grant.ok_or(StoredRootError::ReplaySource {
            source: SourceError::UnreportedTypedFailure,
        })?;
        let names = self.names;
        let reply_guard = const {
            if GUARD_IN_REPLY {
                size_of::<MemoryReservation<'_, '_, A>>()
            } else {
                0
            }
        };
        if source.pending_document_bytes() == 0
            && layout.is_some()
            && projection_checkpoint()
                .map_err(|source| StoredRootError::ReplaySource {
                    source: source.into(),
                })?
                .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let Some((positions, frame)) = layout else {
            let ControlFlow::Continue(root) = source.into_root(Some(grant))? else {
                return Ok(ControlFlow::Break(()));
            };
            let bytes = precision_wire_model::checked_workspace_size(
                0,
                &[
                    size_of::<(&CanonicalStoredRoot<'_, '_, '_, A, Root>, &[&str; N], bool)>(),
                    size_of::<&mut StoredMemberReplay<'_, 'source, 'workspace, 'resources, A, N>>(),
                ],
            )
            .map_err(|source| StoredRootError::ReplaySource {
                source: source.into(),
            })?;
            if admit_member_phase::<A, Root::Error>(&mut *grant, bytes, root.document.span().start)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let document = &root;
            let mut opened = false;
            let result = (self.inspect)(
                grant,
                &mut move |visitor| {
                    if std::mem::replace(&mut opened, true) {
                        return Err(SourceError::from(
                            precision_wire_model::ProjectionError::RepeatedRoot,
                        ));
                    }
                    document.with_source_member_context(names, visitor)
                },
                StoredInspectionReply::default(),
            );
            let released = grant.shrink(bytes);
            debug_assert!(released);
            return Ok(ControlFlow::Continue((root, result)));
        };
        let observation = size_of::<DeclaredRootObservation<P, N>>();
        let can_select_named = LOANED
            && ADMITTED_OPEN
            && observation >= size_of::<Replay<Root, Selection, N>>()
            && !Selection::COMPACT_REPLAY_MEMBERS.is_empty()
            && Selection::COMPACT_REPLAY_MEMBERS.len() <= Replay::<Root, Selection, N>::MAX_FIELDS
            && !source.has_checkpoint()
            && grant
                .workspace()
                .admission()
                .live_memory_admission_is_passive()
            && grant
                .workspace()
                .admission()
                .local_source_checkpoint_is_inert();
        if let Some(terminal) = observed {
            type Selected<R, const N: usize> =
                SelectedObservedPositions<ModelCompactLayout<R, N>, N>;
            let retained_layout =
                size_of::<(MemoryReservation<'_, '_, A>, ObservedTerminalFields<N>)>() as u64
                    - reply_guard as u64;
            if LOANED
                && ADMITTED_OPEN
                && Selection::USES_ONLY_ROOT_TAIL
                && let Some(selected) = Selected::<Root, N>::from_proved(
                    &positions,
                    frame.retained_bytes().saturating_sub(retained_layout),
                )
            {
                drop(positions);
                // The scan's slot is empty. The proof leaves only the
                // selected positions there, under the same reservation.
                let retired = size_of::<DeclaredRootObservation<P, N>>()
                    .saturating_sub(size_of_val(&selected));
                return self.complete_with_positions::<Root, A, _, Selected<Root, N>, _, LOANED, false, GUARD_IN_REPLY>(
                    source,
                    InspectedTerminalPositions { positions: selected, terminal: std::cell::Cell::new(Some(terminal)) },
                    frame,
                    grant,
                    spare_reply + retired,
                );
            }
            let required = selected_replay_capacity::<Root, A, P, Selection, N>() - reply_guard
                + size_of::<ObservedTerminalFields<N>>();
            let positions = if can_select_named
                && self.names.as_slice() == Selection::COMPACT_REPLAY_NAMES
                && frame
                    .retained_bytes()
                    .checked_add(spare_reply as u64)
                    .is_some_and(|available| available >= required as u64)
            {
                match positions.into_terminal_replay_offsets() {
                    Ok(offsets) => {
                        let selected = SelectedReplayPositions::<
                            ModelCompactLayout<Root, N>,
                            Selection,
                            N,
                            true,
                        >::from_offsets(offsets);
                        let retired = observation - size_of_val(&selected);
                        return self.complete_with_positions::<Root, A, _, Replay<Root, Selection, N>, _, LOANED, true, GUARD_IN_REPLY>(
                            source,
                            InspectedTerminalPositions {
                                positions: selected,
                                terminal: std::cell::Cell::new(Some(terminal)),
                            },
                            frame,
                            grant,
                            spare_reply + retired,
                        );
                    }
                    Err(positions) => positions,
                }
            } else {
                positions
            };
            self.complete_with_positions::<Root, A, _, P, _, LOANED, false, GUARD_IN_REPLY>(
                source,
                InspectedTerminalPositions {
                    positions,
                    terminal: std::cell::Cell::new(Some(terminal)),
                },
                frame,
                grant,
                spare_reply,
            )
        } else {
            let positions = if can_select_named {
                let required =
                    (selected_replay_capacity::<Root, A, P, Selection, N>() - reply_guard) as u64;
                if frame
                    .retained_bytes()
                    .checked_add(spare_reply as u64)
                    .is_some_and(|available| available >= required)
                {
                    match positions.into_terminal_replay_offsets() {
                        Ok(offsets) => {
                            // The original grammar payload was consumed. The
                            // same reply now owns the reduced selection.
                            let retired = observation - size_of::<Replay<Root, Selection, N>>();
                            if self.names.as_slice() == Selection::COMPACT_REPLAY_NAMES {
                                let positions =
                                    SelectedReplayPositions::<
                                        ModelCompactLayout<Root, N>,
                                        Selection,
                                        N,
                                        true,
                                    >::from_offsets(offsets);
                                return self.complete_with_positions::<Root, A, _, Replay<Root, Selection, N>, _, LOANED, false, GUARD_IN_REPLY>(
                                    source, positions, frame, grant, spare_reply + retired,
                                );
                            }
                            let positions = Replay::<Root, Selection, N>::from_offsets(offsets);
                            return self.complete_with_positions::<Root, A, _, Replay<Root, Selection, N>, _, LOANED, false, GUARD_IN_REPLY>(
                                source, positions, frame, grant, spare_reply + retired,
                            );
                        }
                        Err(positions) => positions,
                    }
                } else {
                    positions
                }
            } else {
                positions
            };
            self.complete_with_positions::<Root, A, _, P, _, LOANED, false, GUARD_IN_REPLY>(
                source,
                positions,
                frame,
                grant,
                spare_reply,
            )
        }
    }
}

impl<Inspect, Selection, const N: usize, const ADMITTED_OPEN: bool>
    InspectStoredLayout<'_, Inspect, Selection, N, ADMITTED_OPEN>
{
    fn complete_with_positions<
        'source,
        'workspace,
        'resources,
        Root,
        A,
        P,
        Original,
        Output,
        const LOANED: bool,
        const NAMED_TERMINAL: bool,
        const GUARD_IN_REPLY: bool,
    >(
        self,
        source: impl StoredInspectionSource<'source, 'workspace, 'resources, Root, A>,
        positions: P,
        mut frame: MemoryReservation<'workspace, 'resources, A>,
        grant: &mut MemoryReservation<'workspace, 'resources, A>,
        spare_reply: usize,
    ) -> StoredRootFlow<
        ReadRoot<'source, 'workspace, 'resources, A, Root, Output>,
        A::Error,
        Root::Error,
    >
    where
        Root: StoredObjectModel<N>,
        A: ResourceAdmission + ?Sized,
        P: PositionSlots<N>,
        Selection: StoredInspectionFields,
        Inspect: FnOnce(
            &mut MemoryReservation<'workspace, 'resources, A>,
            &mut StoredMemberReplay<'_, 'source, 'workspace, 'resources, A, N>,
            StoredInspectionReply<N>,
        ) -> Output,
    {
        let loaned_positions = if LOANED { size_of::<Original>() } else { 0 };
        let reply_guard = const {
            if GUARD_IN_REPLY {
                size_of::<MemoryReservation<'_, '_, A>>()
            } else {
                0
            }
        };
        let preparation_reply = if LOANED && ADMITTED_OPEN {
            spare_reply
        } else {
            0
        };
        let terminal_bytes = StoredInspectionReply::<N>::TERMINAL_BYTES as u64;
        // Once the original reply covers the full admission result, replay
        // can use its type's width. It need not retain the opening's count.
        let funded = LOANED
            && ADMITTED_OPEN
            && preparation_reply >= super::declared_object::member_admission_reply_bytes::<A>()
            && std::ptr::eq(frame.workspace(), grant.workspace())
            && frame
                .workspace()
                .admission()
                .live_memory_admission_is_passive();
        let transfer = NAMED_TERMINAL
            && Selection::TAKES_TERMINAL_RECEIPT
            && terminal_bytes != 0
            && funded
            && frame.has_unregistered_debit()
            && grant.has_unregistered_debit();
        let fixed_reply = funded
            && frame
                .workspace()
                .admission()
                .local_source_checkpoint_is_inert();
        let waiting = inspection_waiting_bytes::<Root, A, N>(
            size_of::<Option<(P, MemoryReservation<'_, '_, A>)>>() - reply_guard,
            loaned_positions,
            LOANED.then_some(preparation_reply),
            transfer,
            fixed_reply,
        )
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?;
        let ControlFlow::Continue(root) =
            Self::admit_inspection_document::<Root, A>(source, &mut frame, grant, waiting)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let vacant = if LOANED { spare_reply } else { 0 };
        if transfer {
            return self.inspect_with_terminal::<Root, A, P, Original, Output, GUARD_IN_REPLY>(
                root, positions, frame, grant, vacant,
            );
        }
        if fixed_reply {
            return self.inspect_reordered::<Root, A, P, Original, Output, LOANED, GUARD_IN_REPLY>(
                root,
                positions,
                frame,
                grant,
                vacant,
                super::declared_object::member_admission_reply_bytes::<A>,
            );
        }
        self.inspect_reordered::<Root, A, P, Original, Output, LOANED, GUARD_IN_REPLY>(
            root,
            positions,
            frame,
            grant,
            vacant,
            move || preparation_reply,
        )
    }

    fn admit_inspection_document<
        'source,
        'workspace,
        'resources,
        Root: SourceModel,
        A: ResourceAdmission + ?Sized,
    >(
        source: impl StoredInspectionSource<'source, 'workspace, 'resources, Root, A>,
        frame: &mut MemoryReservation<'workspace, 'resources, A>,
        grant: &mut MemoryReservation<'workspace, 'resources, A>,
        waiting: u64,
    ) -> StoredRootFlow<
        CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
        A::Error,
        Root::Error,
    > {
        let retained = frame.retained_bytes();
        let retired = retained.saturating_sub(waiting);
        let document = source.pending_document_bytes();
        let released_before_document = document != 0
            && retired != 0
            && frame
                .workspace()
                .retained_bytes()
                .checked_sub(retired)
                .and_then(|current| current.checked_add(document))
                .and_then(|extent| {
                    frame
                        .workspace()
                        .admission()
                        .check_pass_memory_extent(extent)
                })
                .is_some_and(|checked| checked.is_ok());
        if released_before_document {
            let released = frame.shrink(retired);
            debug_assert!(released);
        }
        let ControlFlow::Continue(root) = source.into_root(Some(grant))? else {
            return Ok(ControlFlow::Break(()));
        };
        if document != 0
            && projection_checkpoint()
                .map_err(|source| StoredRootError::ReplaySource {
                    source: source.into(),
                })?
                .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let additional = waiting.saturating_sub(retained);
        if additional != 0
            && admit_member_phase::<A, Root::Error>(frame, additional, root.document.span().start)?
                .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if !released_before_document {
            let released = frame.shrink(retired);
            debug_assert!(released);
        }
        Ok(ControlFlow::Continue(root))
    }

    fn inspect_with_terminal<
        'source,
        'workspace,
        'resources,
        Root,
        A,
        P,
        Original,
        Output,
        const GUARD_IN_REPLY: bool,
    >(
        self,
        root: CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
        positions: P,
        mut frame: MemoryReservation<'workspace, 'resources, A>,
        grant: &mut MemoryReservation<'workspace, 'resources, A>,
        vacant: usize,
    ) -> StoredRootFlow<
        ReadRoot<'source, 'workspace, 'resources, A, Root, Output>,
        A::Error,
        Root::Error,
    >
    where
        Root: StoredObjectModel<N>,
        A: ResourceAdmission + ?Sized,
        P: PositionSlots<N>,
        Inspect: FnOnce(
            &mut MemoryReservation<'workspace, 'resources, A>,
            &mut StoredMemberReplay<'_, 'source, 'workspace, 'resources, A, N>,
            StoredInspectionReply<N>,
        ) -> Output,
    {
        let terminal_bytes = StoredInspectionReply::<N>::TERMINAL_BYTES as u64;
        let offset = root.document.span().start;
        debug_assert!(frame.retained_bytes() >= terminal_bytes);
        let admission = grant.grow_from(&mut frame, terminal_bytes, terminal_bytes);
        let ControlFlow::Continue(admission) =
            precision_wire_model::projection_checkpoint_after(admission).map_err(|source| {
                StoredRootError::ReplaySource {
                    source: source.into(),
                }
            })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        admission.map_err(|source| StoredRootError::ReplaySource {
            source: SourceError::Admission { offset, source },
        })?;
        let document = &root.document;
        let mut pending = Some((positions, frame));
        let result = (self.inspect)(
            grant,
            &mut move |mut visitor| {
                let (positions, frame) = pending.take().ok_or_else(|| {
                    SourceError::from(precision_wire_model::ProjectionError::RepeatedRoot)
                })?;
                let loaned_positions =
                    size_of::<Original>() + StoredInspectionReply::<N>::TERMINAL_BYTES;
                super::declared_object::lend_declared_members(
                    document,
                    positions,
                    frame,
                    super::declared_object::MemberReplyLoan::new(loaned_positions, GUARD_IN_REPLY),
                    super::declared_object::member_admission_reply_bytes::<A>,
                    |_| Some(0),
                    &mut visitor,
                )
            },
            StoredInspectionReply::new(vacant, true),
        );
        Ok(ControlFlow::Continue((root, result)))
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "every inspection path returns the failure type of its caller"
    )]
    fn inspect_reordered<
        'source,
        'workspace,
        'resources,
        Root,
        A,
        P,
        Original,
        Output,
        const LOANED: bool,
        const GUARD_IN_REPLY: bool,
    >(
        self,
        root: CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>,
        positions: P,
        frame: MemoryReservation<'workspace, 'resources, A>,
        grant: &mut MemoryReservation<'workspace, 'resources, A>,
        vacant: usize,
        preparation_reply: impl Fn() -> usize + Copy,
    ) -> StoredRootFlow<
        ReadRoot<'source, 'workspace, 'resources, A, Root, Output>,
        A::Error,
        Root::Error,
    >
    where
        Root: StoredObjectModel<N>,
        A: ResourceAdmission + ?Sized,
        P: PositionSlots<N>,
        Inspect: FnOnce(
            &mut MemoryReservation<'workspace, 'resources, A>,
            &mut StoredMemberReplay<'_, 'source, 'workspace, 'resources, A, N>,
            StoredInspectionReply<N>,
        ) -> Output,
    {
        let replay = (&root.document, self.names, preparation_reply);
        let mut pending = Some((positions, frame));
        let result = (self.inspect)(
            grant,
            &mut move |mut visitor| {
                let (positions, frame) = pending.take().ok_or_else(|| {
                    SourceError::from(precision_wire_model::ProjectionError::RepeatedRoot)
                })?;
                let (document, names, preparation_reply) = replay;
                // The preparation reply is consumed by the member admission.
                // Keep the fixed capacity as a type while selecting member order.
                let loaned_positions = if LOANED { size_of::<Original>() } else { 0 };
                if names == &Root::MEMBERS || positions.proves_requested_order(names) {
                    return super::declared_object::lend_declared_members(
                        document,
                        positions,
                        frame,
                        super::declared_object::MemberReplyLoan::new(
                            loaned_positions,
                            GUARD_IN_REPLY,
                        ),
                        preparation_reply,
                        |_| Some(0),
                        &mut visitor,
                    );
                }
                let positions = RequestedPositions::<_, ModelCompactLayout<Root, N>, N> {
                    positions,
                    requested: names,
                    declaration: PhantomData,
                };
                super::declared_object::lend_declared_members(
                    document,
                    positions,
                    frame,
                    super::declared_object::MemberReplyLoan::new(loaned_positions, GUARD_IN_REPLY),
                    preparation_reply,
                    |_| Some(0),
                    &mut visitor,
                )
            },
            StoredInspectionReply::new(vacant, false),
        );
        Ok(ControlFlow::Continue((root, result)))
    }
}

fn inspection_waiting_bytes<Root, A: ResourceAdmission + ?Sized, const N: usize>(
    layout: usize,
    loaned_positions: usize,
    pending_reply: Option<usize>,
    transferred_terminal: bool,
    fixed_reply: bool,
) -> Result<u64, ProjectionError> {
    let argument = pending_reply
        .filter(|&space| !fixed_reply && space < size_of::<usize>())
        .map_or(0, |_| size_of::<usize>());
    let replay = if transferred_terminal {
        size_of::<&SourceDocument<'_, '_, '_, A>>()
    } else if fixed_reply {
        size_of::<(&SourceDocument<'_, '_, '_, A>, &[&str; N])>()
    } else {
        size_of::<(&CanonicalStoredRoot<'_, '_, '_, A, Root>, &[&str; N], usize)>()
    };
    precision_wire_model::checked_workspace_size(
        0,
        &[
            layout - loaned_positions,
            replay,
            size_of::<&mut StoredMemberReplay<'_, '_, '_, '_, A, N>>(),
            argument,
        ],
    )
}

fn selected_replay_capacity<Root, A, P, Selection, const N: usize>() -> usize
where
    A: ResourceAdmission + ?Sized,
    P: FieldwisePositions<N>,
    Selection: StoredInspectionFields,
{
    let resident = size_of::<(MemoryReservation<'_, '_, A>, usize)>() + size_of::<u64>();
    resident
        + SelectedReplayPositions::<ModelCompactLayout<Root, N>, Selection, N>::handoff_workspace::<P>(
        )
}

fn ordinary_comparison_workspace<A, Positions, const N: usize>(
    rebuild_view: bool,
) -> Result<u64, ProjectionError>
where
    A: ResourceAdmission + ?Sized,
    Positions: FieldwisePositions<N>,
{
    let guard_borrow = size_of::<&mut MemoryReservation<'_, '_, A>>() as u64;
    precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<CompareSink<'_>>(),
            size_of::<(&str, usize, EmissionMode, &mut CompareSink<'_>)>(),
            if Positions::OBSERVES_LITERALS {
                size_of::<(EmissionMode, &mut dyn EmissionSink)>()
            } else {
                0
            },
            if rebuild_view {
                size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, N>>()
            } else {
                0
            },
        ],
    )
    .map(|working| working.max(guard_borrow))
}

struct RecordComparisonWorkspace {
    admission: u64,
    proof: u64,
    covers_emission: bool,
}

fn record_comparison_workspace<Root, A, Positions, const N: usize>(
    frame: &MemoryReservation<'_, '_, A>,
    reply: usize,
    ordinary: u64,
    retain_terminal: bool,
) -> Result<RecordComparisonWorkspace, ProjectionError>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    Positions: FieldwisePositions<N>,
{
    let proof = observed_record_workspace::<Root, Positions, N>(retain_terminal)?;
    // The true receipt and verdict may occupy the original reply while
    // the comparison only needs extra capacity for live proof work.
    let receipt = size_of::<(Option<Option<ObservedTerminalFields<N>>>, bool)>() as u64;
    let extra = precision_wire_model::checked_workspace_size(
        receipt.max(proof.saturating_sub(reply as u64)),
        &[size_of::<(u64, u64, u64)>()],
    )?;
    if extra <= ordinary
        && record_comparison_can_probe::<A>(reply)
        && frame
            .workspace()
            .retained_bytes()
            .checked_add(extra)
            .and_then(|extent| {
                frame
                    .workspace()
                    .admission()
                    .check_pass_memory_extent(extent)
            })
            .is_some_and(|checked| checked.is_ok())
    {
        return Ok(RecordComparisonWorkspace {
            admission: extra,
            proof,
            covers_emission: false,
        });
    }
    let full = ordinary.max(proof);
    Ok(RecordComparisonWorkspace {
        admission: full,
        proof: full,
        covers_emission: true,
    })
}

fn record_comparison_can_probe<A: ResourceAdmission + ?Sized>(reply: usize) -> bool {
    size_of::<Option<Result<(), A::Error>>>() + size_of::<(u64, u64, u64, u64)>() <= reply
}

fn terminal_receipt_can_take_comparison<Root, A, Positions, const N: usize>(
    frame: &MemoryReservation<'_, '_, A>,
    reply: usize,
) -> bool
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    Positions: FieldwisePositions<N>,
{
    if !record_comparison_can_probe::<A>(reply) {
        return false;
    }
    let Ok(ordinary) = ordinary_comparison_workspace::<A, Positions, N>(true) else {
        return false;
    };
    let Ok(phase) =
        record_comparison_workspace::<Root, A, Positions, N>(frame, reply, ordinary, true)
    else {
        return false;
    };
    // The comparison remains funded when the compact opening creates its
    // separate layout guard. Both must fit before taking this optional path.
    let guard = size_of::<MemoryReservation<'_, '_, A>>() as u64;
    frame
        .workspace()
        .retained_bytes()
        .checked_add(phase.admission)
        .and_then(|extent| extent.checked_add(guard))
        .and_then(|extent| {
            frame
                .workspace()
                .admission()
                .check_pass_memory_extent(extent)
        })
        .is_some_and(|checked| checked.is_ok())
}

fn admit_member_phase<A, Domain>(
    frame: &mut MemoryReservation<'_, '_, A>,
    bytes: u64,
    offset: usize,
) -> Result<ControlFlow<()>, StoredRootError<A::Error, Domain>>
where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
{
    let admitted = frame.grow(bytes);
    if projection_checkpoint()
        .map_err(|source| StoredRootError::ReplaySource {
            source: source.into(),
        })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| StoredRootError::ReplaySource {
        source: SourceError::Admission { offset, source },
    })?;
    Ok(ControlFlow::Continue(()))
}

/// Validates every model member under the phase admitted by the original row.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the validation owns the members, whose borrow ends with it"
)]
fn validate_members<'workspace, 'resources, Root, A, const N: usize>(
    members: CanonicalStoredMembers<'_, '_, 'workspace, 'resources, A, N>,
    frame: &mut MemoryReservation<'workspace, 'resources, A>,
) -> Result<ControlFlow<()>, StoredRootError<A::Error, Root::Error>>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    let mut validation = StoredMemberValidation {
        members: &members,
        frame,
        index: 0,
        domain: PhantomData,
    };
    while validation.index < N {
        if finish_member_validation(Root::validate_member(&mut validation))?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        validation.index += 1;
    }
    Ok(ControlFlow::Continue(()))
}

fn terminal_validation_workspace<Root, A, const N: usize>() -> u64
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    // The step keeps only the borrowed view and ordinal. After the prefix
    // ends the last-member validator borrows the same view and its frame.
    size_of::<(&CanonicalStoredMembers<'_, '_, '_, '_, A, N>, usize)>().max(size_of::<
        StoredLastMemberValidation<'_, '_, '_, '_, '_, A, Root::Error, N>,
    >()) as u64
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "the validation owns the members, whose borrow ends with it"
)]
fn validate_terminal_member<'workspace, 'resources, Root, A, const N: usize>(
    members: CanonicalStoredMembers<'_, '_, 'workspace, 'resources, A, N>,
    frame: &mut MemoryReservation<'workspace, 'resources, A>,
) -> Result<ControlFlow<(), bool>, StoredRootError<A::Error, Root::Error>>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    // The ordinal and its proof use the original reply before the last
    // member has any result to retain.
    let index = N - 1;
    if members.document.checkpoint.is_none()
        && frame
            .workspace()
            .admission()
            .shares_live_and_source_admission()
        && let Some((slot, names)) = Root::COMPACT_DECLARED_MEMBER
        && slot == index
        && let Some(start) = members.positions.get(index)
        && let Some(end) = members
            .positions
            .proved_declared_member_end(start.value(), names)
        && let Ok(start) = u16::try_from(start.value())
    {
        let document = members.document;
        let first_literal_end = members
            .positions
            .proved_declared_first_literal(usize::from(start), names)
            .and_then(|(_, end)| std::num::NonZeroU16::new(end));
        let completed = size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, N>>() as u64
            + terminal_validation_workspace::<Root, A, N>();
        let retired = completed - terminal_member_resident::<A>();
        let projected = Root::validate_observed_terminal_member(StoredTerminalMemberValidation {
            document,
            frame,
            span: (start, end),
            first_literal_end,
            retired,
            reply_bytes: stored_object_reply_bytes::<A, Root::Error>(true),
            domain: PhantomData,
        });
        return finish_member_validation(projected).map(|flow| flow.map_continue(|()| true));
    }
    finish_member_validation(Root::validate_last_member(StoredLastMemberValidation {
        members: &members,
        frame,
        domain: PhantomData,
    }))
    .map(|flow| flow.map_continue(|()| false))
}

fn terminal_member_resident<A: ResourceAdmission + ?Sized>() -> u64 {
    size_of::<(
        &SourceDocument<'_, '_, '_, A>,
        &mut MemoryReservation<'_, '_, A>,
    )>() as u64
}

fn stored_object_reply_bytes<A: ResourceAdmission + ?Sized, Domain: Error + 'static>(
    observed: bool,
) -> usize {
    let reply = size_of::<Result<ControlFlow<()>, StoredRootError<A::Error, Domain>>>()
        .max(size_of::<
            Result<Option<Projection>, ModelSourceError<A::Error, Domain, EmissionError>>,
        >())
        .max(size_of::<
            Result<Projection, ModelSourceError<A::Error, Domain, EmissionError>>,
        >())
        .max(size_of::<
            Result<ControlFlow<(), u8>, ModelSourceError<A::Error, Domain, EmissionError>>,
        >());
    if observed {
        let checking = checkpoint_reply_bytes::<A, Infallible>()
            + size_of::<(std::num::NonZeroU16, u8, std::num::NonZeroU16)>();
        let sending = size_of::<(&[u8], Result<(), EmissionError>)>();
        reply.max(checking).max(sending)
    } else {
        reply
    }
}

fn finish_member_validation<A: Error + 'static, Domain: Error + 'static>(
    projected: super::nested::Projected<A, Domain>,
) -> Result<ControlFlow<()>, StoredRootError<A, Domain>> {
    match projected {
        Ok(Some(Projection::Completed)) => Ok(ControlFlow::Continue(())),
        Ok(Some(Projection::Stopped)) => Ok(ControlFlow::Break(())),
        Ok(None) => Err(StoredRootError::Emission {
            source: EmissionError::ReplayChanged,
        }),
        Err(ModelSourceError::Source { source }) => Err(StoredRootError::ReplaySource { source }),
        Err(ModelSourceError::Domain { source }) => Err(StoredRootError::Model { source }),
        Err(ModelSourceError::Visitor { source }) => Err(StoredRootError::Emission { source }),
    }
}

struct ProvedPrefixTerminal {
    start: u16,
    end: u16,
    first_end: Option<std::num::NonZeroU16>,
}

fn proves_prefix_with_terminal<Root, Positions, const N: usize>(
    positions: &Positions,
    reply: usize,
) -> Option<()>
where
    Root: StoredObjectModel<N>,
    Positions: FieldwisePositions<N>,
{
    let declaration = size_of::<(&Positions, usize, Option<(usize, &[&str])>)>();
    let terminal = size_of::<(&Positions, usize, &[&str], Option<u16>)>();
    let lookup = size_of::<(
        &Positions,
        u8,
        &[ObservedRecordField],
        Option<&ObservedRecordField>,
    )>();
    let proving = size_of::<(
        &Positions,
        u8,
        ObservedRecordField,
        Option<(std::num::NonZeroU16, u8)>,
    )>();
    if declaration.max(terminal).max(lookup).max(proving) > reply
        || !Root::VALIDATES_TERMINAL_MEMBER
    {
        return None;
    }
    let index = Root::COMPACT_DECLARED_MEMBER?.0;
    if index.checked_add(1)? != N
        || index != Root::OBSERVED_RECORD_LAYOUT.as_ref()?.fields.len()
        || index > usize::from(u8::MAX)
    {
        return None;
    }
    let start = positions.get(index)?.value();
    positions.proved_declared_member_end(start, Root::COMPACT_DECLARED_MEMBER?.1)?;
    // The terminal and its declaration are gone before the prefix borrows
    // a field. Look up one static field at a time under the original reply.
    let mut slot = 0_u8;
    while let Some(&field) = Root::OBSERVED_RECORD_LAYOUT
        .as_ref()?
        .fields
        .get(usize::from(slot))
    {
        proved_prefix_literal(positions, usize::from(slot), field)?;
        slot = slot.checked_add(1)?;
    }
    Some(())
}

fn observed_terminal_location<Root, Positions, const N: usize>(
    positions: &Positions,
) -> Option<ProvedPrefixTerminal>
where
    Root: StoredObjectModel<N>,
    Positions: FieldwisePositions<N>,
{
    let (index, names) = Root::COMPACT_DECLARED_MEMBER?;
    let start = positions.get(index)?.value();
    let end = positions.proved_declared_member_end(start, names)?;
    let first_end = positions
        .proved_declared_first_literal(start, names)
        .and_then(|(_, end)| std::num::NonZeroU16::new(end));
    Some(ProvedPrefixTerminal {
        start: u16::try_from(start).ok()?,
        end,
        first_end,
    })
}

fn proved_prefix_literal<Positions: PositionSlots<N>, const N: usize>(
    positions: &Positions,
    slot: usize,
    field: ObservedRecordField,
) -> Option<(std::num::NonZeroU16, u8)> {
    use super::positions::ProvedLiteral;
    match field {
        ObservedRecordField::Unsigned => positions.proved_literal(slot, ProvedLiteral::Unsigned),
        ObservedRecordField::Sha256 { nullable } => {
            positions.proved_literal(slot, ProvedLiteral::Sha256 { nullable })
        }
        ObservedRecordField::ScalarObject { nullable } => {
            positions.proved_declared_scalar(slot).or_else(|| {
                if nullable {
                    positions.proved_literal(slot, ProvedLiteral::Null)
                } else {
                    None
                }
            })
        }
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "the proof consumes the location it was given"
)]
fn prove_compact_terminal<Root: StoredObjectModel<N>, const N: usize>(
    bytes: &[u8],
    location: ProvedPrefixTerminal,
    available: usize,
) -> Option<()> {
    let tail = {
        let choosing = size_of::<(&[u8], ProvedPrefixTerminal, usize)>();
        if choosing > available || const { compact_terminal_workspace::<Root, N>() } > available {
            return None;
        }
        let first = location.first_end?.get();
        if first <= location.start || first >= location.end {
            return None;
        }
        bytes.get(usize::from(first)..usize::from(location.end))?
    };
    prove_empty_bounds_terminal_tail::<Root, N>(tail, |_, _| Some(()))
}

const fn compact_terminal_workspace<Root: StoredObjectModel<N>, const N: usize>() -> usize {
    let Some(layout) = Root::OBSERVED_RECORD_LAYOUT else {
        return usize::MAX;
    };
    let Some((_, names)) = Root::COMPACT_DECLARED_MEMBER else {
        return usize::MAX;
    };
    if !Root::OBSERVED_DECLARED_TERMINAL_PROVES_LAYOUT
        || names.len() < 2
        || names.len() > u8::MAX as usize
        || names.len() - 2 != layout.tail.len()
    {
        return usize::MAX;
    }
    let mut peak =
        size_of::<(&[u8], &str, bool, Option<&[u8]>, fn(&[u8]) -> Option<&[u8]>)>() as u64;
    let mut rest = layout.tail;
    while let [literal, following @ ..] = rest {
        if literal.scratch > peak {
            peak = literal.scratch;
        }
        rest = following;
    }
    crate::codec::native_size(peak).saturating_add(size_of::<u8>())
}

fn prove_empty_bounds_terminal_tail<Root: StoredObjectModel<N>, const N: usize>(
    remaining: &[u8],
    mut observe: impl FnMut(usize, &[u8]) -> Option<()>,
) -> Option<()> {
    use super::member_literal::declared_member_value;

    let mut remaining = {
        let (_, names) = Root::COMPACT_DECLARED_MEMBER?;
        let bounds = declared_member_value(remaining, names.get(1)?, false)?;
        // The resource-bounds reader accepts this exact empty map.
        let tail = bounds.strip_prefix(b"{}")?;
        observe(0, bounds)?;
        tail
    };
    let mut slot = 0_u8;
    loop {
        let layout: &'static Option<ObservedRecordLayout> = &Root::OBSERVED_RECORD_LAYOUT;
        let Some(read) = layout
            .as_ref()?
            .tail
            .get(usize::from(slot))
            .map(|literal| literal.read_tail)
        else {
            break;
        };
        let value = {
            let (_, names) = Root::COMPACT_DECLARED_MEMBER?;
            declared_member_value(remaining, names.get(usize::from(slot) + 2)?, false)?
        };
        // The source cursor and member name have moved into the reader.
        // Only the ordinal is still needed when the reader returns.
        observe(usize::from(slot) + 1, value)?;
        remaining = read(value)?;
        slot += 1;
    }
    (remaining == b"}").then_some(())
}

fn proved_prefix_replay_bytes<A: ResourceAdmission + ?Sized, Domain: Error + 'static>() -> usize {
    let checking =
        size_of::<std::ops::Range<u8>>() + size_of::<Result<ControlFlow<()>, ProjectionError>>();
    checking.max(size_of::<
        Result<ControlFlow<()>, StoredRootError<A::Error, Domain>>,
    >())
}

fn replay_proved_prefix(count: u8) -> Result<ControlFlow<()>, ProjectionError> {
    let checkpoint = || {
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        projection_checkpoint()
    };
    for _ in 0..count {
        if super::nested::checkpoint_proved_literal(checkpoint)?.is_break()
            || checkpoint()?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(()))
}

fn exact_member_separator(
    bytes: &[u8],
    after: u16,
    value: u16,
    name: &&str,
    first: bool,
) -> Option<()> {
    let start = if first {
        after
    } else {
        if bytes.get(usize::from(after)) != Some(&b',') {
            return None;
        }
        after.checked_add(1)?
    };
    let gap = bytes.get(usize::from(start)..usize::from(value))?;
    super::member_literal::known_member_value_after_separator(gap, name)?
        .is_empty()
        .then_some(())
}

fn proved_compact_record_prefix<'source, Root, Positions, const N: usize>(
    bytes: &'source [u8],
    positions: &Positions,
    available: usize,
) -> Option<&'source [u8]>
where
    Root: StoredObjectModel<N>,
    Positions: FieldwisePositions<N>,
{
    let cursor = size_of::<(&[u8], &Positions, u16, u8, u8, bool)>();
    // The comma and position offsets retire before widening the schema name.
    let separator =
        size_of::<(&[u8], &&str, u16, u16, bool)>().max(size_of::<(Option<&[u8]>, &str)>());
    let literal = size_of::<(ObservedRecordField, Option<(std::num::NonZeroU16, u8)>)>();
    let terminal = size_of::<(&[u8], &Positions, &[&str], u16, u16, u16, u16, bool)>();
    if cursor + separator.max(literal) > available || terminal > available {
        return None;
    }

    if !const {
        use super::member_literal::member_names_are_plain;
        member_names_are_plain(&Root::MEMBERS)
            && match Root::COMPACT_DECLARED_MEMBER {
                Some((_, names)) => member_names_are_plain(names),
                None => false,
            }
    } {
        return None;
    }
    let count = u8::try_from(Root::OBSERVED_RECORD_LAYOUT?.fields.len()).ok()?;
    if bytes.first() != Some(&b'{') || usize::from(count).checked_add(1)? != N {
        return None;
    }
    let mut previous_end = 1_u16;
    let mut slot = 0_u8;
    while slot < count {
        let index = usize::from(slot);
        let field = *Root::OBSERVED_RECORD_LAYOUT?.fields.get(index)?;
        let (position, width) = proved_prefix_literal(positions, index, field)?;
        let start = position.get() - 1;
        exact_member_separator(
            bytes,
            previous_end,
            start,
            Root::MEMBERS.get(index)?,
            slot == 0,
        )?;
        previous_end = start.checked_add(u16::from(width))?;
        slot += 1;
    }

    let terminal = usize::from(count);
    let start = u16::try_from(positions.get(terminal)?.value()).ok()?;
    exact_member_separator(
        bytes,
        previous_end,
        start,
        Root::MEMBERS.get(terminal)?,
        count == 0,
    )?;
    if bytes.get(usize::from(start)) != Some(&b'{') {
        return None;
    }
    let (first, first_end, end, first_name) = {
        let (declared, names) = Root::COMPACT_DECLARED_MEMBER?;
        if declared != terminal {
            return None;
        }
        let end = positions.proved_declared_member_end(usize::from(start), names)?;
        let (first, first_end) =
            positions.proved_declared_first_literal(usize::from(start), names)?;
        (first, first_end, end, names.first()?)
    };
    if bytes.get(usize::from(end)..) != Some(b"}".as_slice()) {
        return None;
    }
    exact_member_separator(bytes, start.checked_add(1)?, first, first_name, true)?;
    bytes.get(usize::from(first_end)..usize::from(end))
}

enum EmptyBoundsRecord<const N: usize> {
    Spelling { terminal_tail: u16 },
    Coordinates(ObservedTerminalFields<N>),
}

fn prove_observed_empty_bounds_record<Root, Positions, const N: usize>(
    bytes: &[u8],
    positions: &Positions,
    available: usize,
    retain_fields: bool,
) -> Option<EmptyBoundsRecord<N>>
where
    Root: StoredObjectModel<N>,
    Positions: FieldwisePositions<N>,
{
    let receipt = size_of::<Option<EmptyBoundsRecord<N>>>();
    let checkpoint = size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    if receipt + checkpoint > available {
        return None;
    }
    let tail = proved_compact_record_prefix::<Root, Positions, N>(bytes, positions, available)?;
    let workspace =
        const { compact_terminal_workspace::<Root, N>() }.checked_add(size_of::<bool>())?;
    if workspace > available {
        return None;
    }
    let recording = receipt + size_of::<(&mut ObservedTerminalFields<N>, usize)>();
    if retain_fields
        && available - workspace >= recording
        && Root::COMPACT_DECLARED_MEMBER?.1.len().checked_sub(1)? == N
    {
        let mut fields = ObservedTerminalFields::empty();
        prove_empty_bounds_terminal_tail::<Root, N>(tail, |index, value| {
            fields.observe(index, value)
        })?;
        return Some(EmptyBoundsRecord::Coordinates(fields));
    }
    prove_empty_bounds_terminal_tail::<Root, N>(tail, |_, _| Some(()))?;
    // The verified tail ends one byte before the outer object's delimiter.
    let terminal_tail = bytes.len().checked_sub(1)?.checked_sub(tail.len())?;
    Some(EmptyBoundsRecord::Spelling {
        terminal_tail: u16::try_from(terminal_tail).ok()?,
    })
}

fn empty_bounds_capture_admission<Root, A, const N: usize>(
    frame: &MemoryReservation<'_, '_, A>,
    reply: usize,
) -> Option<u64>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    if !record_comparison_can_probe::<A>(reply)
        || Root::COMPACT_DECLARED_MEMBER
            .is_none_or(|(_, names)| names.len().checked_sub(1) != Some(N))
    {
        return None;
    }
    let cursor = const { compact_terminal_workspace::<Root, N>() };
    let recording = size_of::<Option<ObservedTerminalFields<N>>>()
        + size_of::<(&mut ObservedTerminalFields<N>, usize)>();
    let bytes = cursor.checked_add(recording)?;
    // Both the spelling verdict and the typed comparison reply have
    // completed. Retain the loan's own extent across the capture.
    let extra = bytes.saturating_sub(reply.saturating_sub(size_of::<u64>())) as u64;
    let extent = frame.workspace().retained_bytes().checked_add(extra)?;
    frame
        .workspace()
        .admission()
        .check_pass_memory_extent(extent)?
        .ok()?;
    Some(extra)
}

fn capture_empty_bounds_coordinates<Root, A, const N: usize>(
    bytes: &[u8],
    terminal_tail: u16,
    frame: &mut MemoryReservation<'_, '_, A>,
    extra: u64,
) -> Result<Option<ObservedTerminalFields<N>>, StoredRootError<A::Error, Root::Error>>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    if extra != 0 {
        frame
            .grow(extra)
            .map_err(|source| StoredRootError::ReplaySource {
                source: SourceError::Admission {
                    offset: usize::from(terminal_tail),
                    source,
                },
            })?;
    }
    let mut fields = ObservedTerminalFields::empty();
    let captured = bytes
        .strip_suffix(b"}")
        .and_then(|bytes| bytes.get(usize::from(terminal_tail)..))
        .and_then(|tail| {
            prove_empty_bounds_terminal_tail::<Root, N>(tail, |index, value| {
                fields.observe(index, value)
            })
        })
        .is_some();
    let released = frame.shrink(extra);
    debug_assert!(released);
    Ok(captured.then_some(fields))
}
fn observed_record_prefix_workspace<Positions>() -> usize {
    let continuation = size_of::<(&[u8], &Positions, usize, u8, u8)>();
    let delimiters = size_of::<(&[u8], &str, Option<&[u8]>, bool)>();
    let scalar = size_of::<(
        &[u8],
        core::slice::Iter<'_, (usize, &[&str], &[StoredScalar])>,
        usize,
        Option<(std::num::NonZeroU16, u8)>,
    )>() + size_of::<(&[&str], &[StoredScalar])>();
    let terminal = size_of::<(&[u8], &[&str], &[u8], u16, u16, u16)>();
    continuation + delimiters.max(scalar).max(terminal)
}

fn observed_record_workspace<Root, Positions, const N: usize>(
    retain_fields: bool,
) -> Result<u64, precision_wire_model::ProjectionError>
where
    Root: StoredObjectModel<N>,
{
    let (Some(layout), Some((_, members))) =
        (Root::OBSERVED_RECORD_LAYOUT, Root::COMPACT_DECLARED_MEMBER)
    else {
        return Ok(0);
    };
    let prefix = observed_record_prefix_workspace::<Positions>() + size_of::<bool>();
    let coordinates = if retain_fields && members.len().checked_sub(1) == Some(N) {
        size_of::<Option<ObservedTerminalFields<N>>>()
    } else {
        0
    };
    let continuation = size_of::<(&[u8], usize, u8, u8)>();
    let delimiters = size_of::<(&str, Option<&[u8]>, bool)>();
    let fields = layout
        .tail
        .iter()
        .map(|literal| literal.scratch)
        .max()
        .unwrap_or(0);
    let tail = precision_wire_model::checked_workspace_size(
        fields.max(delimiters as u64),
        &[coordinates],
    )?;
    let terminal = precision_wire_model::checked_workspace_size(
        super::resource_map::proof_prefix_workspace()?.max(tail),
        &[continuation],
    )?;
    Ok((prefix as u64).max(terminal))
}

fn proved_record_prefix<'source, Root, Positions, const N: usize>(
    bytes: &'source [u8],
    positions: &Positions,
    available: usize,
) -> Option<&'source [u8]>
where
    Root: StoredObjectModel<N>,
    Positions: FieldwisePositions<N>,
{
    use super::member_literal::declared_member_value;
    use super::positions::ProvedLiteral;

    let count = u8::try_from(Root::OBSERVED_RECORD_LAYOUT?.fields.len()).ok()?;
    if usize::from(count) + 1 != N || observed_record_prefix_workspace::<Positions>() > available {
        return None;
    }

    let mut remaining = bytes.strip_prefix(b"{")?;
    let mut slot = 0_u8;
    while slot < count {
        let value =
            declared_member_value(remaining, Root::MEMBERS.get(usize::from(slot))?, slot == 0)?;
        let index = usize::from(slot);
        if positions.get(index)?.value() != bytes.len() - value.len() {
            return None;
        }
        let (_, width) = match *Root::OBSERVED_RECORD_LAYOUT?.fields.get(index)? {
            ObservedRecordField::Unsigned => {
                positions.proved_literal(index, ProvedLiteral::Unsigned)
            }
            ObservedRecordField::Sha256 { nullable } => {
                positions.proved_literal(index, ProvedLiteral::Sha256 { nullable })
            }
            ObservedRecordField::ScalarObject { nullable } => {
                let (_, names, scalars) = Root::COMPACT_SCALAR_MEMBERS
                    .iter()
                    .find(|(slot, _, _)| *slot == index)?;
                let null = || {
                    nullable
                        .then(|| positions.proved_literal(index, ProvedLiteral::Null))
                        .flatten()
                };
                positions
                    .proved_scalar_object(index, names, scalars)
                    .or_else(null)
            }
        }?;
        remaining = value.get(usize::from(width)..)?;
        slot += 1;
    }

    let (terminal, names) = Root::COMPACT_DECLARED_MEMBER?;
    if usize::from(slot) != terminal || names.len() < 2 {
        return None;
    }
    let object = declared_member_value(remaining, Root::MEMBERS.get(terminal)?, slot == 0)?;
    let start = bytes.len() - object.len();
    let end = positions.proved_declared_member_end(start, names)?;
    if bytes.get(usize::from(end)..)? != b"}" {
        return None;
    }
    let (first, first_end) = positions.proved_declared_first_literal(start, names)?;
    let value = declared_member_value(object.strip_prefix(b"{")?, names.first()?, true)?;
    if usize::from(first) != bytes.len() - value.len() {
        return None;
    }
    bytes.get(usize::from(first_end)..usize::from(end))
}

#[expect(
    clippy::option_option,
    reason = "an absent proof differs from a proof whose fields are not retained"
)]
fn proved_terminal_record<Root, const N: usize>(
    mut remaining: &[u8],
    available: usize,
    retain_fields: bool,
) -> Option<Option<ObservedTerminalFields<N>>>
where
    Root: StoredObjectModel<N>,
{
    use super::member_literal::declared_member_value;

    let count = u8::try_from(Root::COMPACT_DECLARED_MEMBER?.1.len()).ok()?;
    if usize::from(count).checked_sub(2)? != Root::OBSERVED_RECORD_LAYOUT?.tail.len() {
        return None;
    }
    let continuation = size_of::<(&[u8], usize, u8, u8)>();
    let value_workspace = available.checked_sub(continuation)?;
    let delimiters = size_of::<(&str, Option<&[u8]>, bool)>();
    if delimiters > value_workspace {
        return None;
    }

    // The resource parser retires before the declared field table is created.
    let bounds = declared_member_value(remaining, Root::COMPACT_DECLARED_MEMBER?.1.get(1)?, false)?;
    let width = super::resource_map::prove_prefix(bounds, value_workspace)?;
    let bounds_from_end = u16::try_from(bounds.len()).ok()?;
    remaining = bounds.get(usize::from(width.get())..)?;
    let retained = value_workspace.checked_sub(size_of::<Option<ObservedTerminalFields<N>>>());
    let mut fields = if retain_fields
        && usize::from(count).checked_sub(1)? == N
        && retained.is_some_and(|room| delimiters <= room)
        && Root::OBSERVED_RECORD_LAYOUT?
            .tail
            .iter()
            .all(|field| retained.is_some_and(|room| field.scratch <= room as u64))
    {
        let mut fields = ObservedTerminalFields::empty();
        fields.observe_distance(0, bounds_from_end)?;
        Some(fields)
    } else {
        None
    };

    let mut index = 2_u8;
    while index < count {
        let value = declared_member_value(
            remaining,
            Root::COMPACT_DECLARED_MEMBER?.1.get(usize::from(index))?,
            false,
        )?;
        let literal = Root::OBSERVED_RECORD_LAYOUT?
            .tail
            .get(usize::from(index - 2))?;
        if literal.scratch > value_workspace as u64 {
            return None;
        }
        if let Some(fields) = &mut fields {
            fields.observe(usize::from(index - 1), value)?;
        }
        remaining = (literal.read_tail)(value)?;
        index += 1;
    }
    (remaining == b"}").then_some(fields)
}

#[expect(
    clippy::option_option,
    reason = "an absent proof differs from a proof whose fields are not retained"
)]
fn prove_observed_record<Root, Positions, const N: usize>(
    bytes: &[u8],
    positions: &Positions,
    available: usize,
    retain_fields: bool,
) -> Option<Option<ObservedTerminalFields<N>>>
where
    Root: StoredObjectModel<N>,
    Positions: FieldwisePositions<N>,
{
    if bytes.len() > usize::from(u16::MAX) {
        return None;
    }
    let prefix_workspace = available.checked_sub(size_of::<bool>())?;
    let terminal = proved_record_prefix::<Root, Positions, N>(bytes, positions, prefix_workspace)?;
    proved_terminal_record::<Root, N>(terminal, available, retain_fields)
}

fn compare_members<Root, A, const N: usize>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, N>,
    mode: EmissionMode,
) -> Result<ControlFlow<()>, StoredRootError<A::Error, Root::Error>>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    let mut compare = CompareSink::new(members.document.bytes);
    let projected = project_fields::<Root, A, N>(members, Some((mode, &mut compare)));
    finish_stored_projection(projected, compare)
}

pub(super) fn projected_member_reply_bytes<
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
>() -> usize {
    size_of::<super::nested::Projected<A::Error, Domain>>()
        .max(size_of::<
            Result<Projection, ModelSourceError<A::Error, Domain, EmissionError>>,
        >())
        .max(size_of::<
            Result<ControlFlow<(), u8>, ModelSourceError<A::Error, Domain, EmissionError>>,
        >())
        .max(
            size_of::<Result<(), A::Error>>()
                + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>(),
        )
}

fn observed_literal_workspace<A: ResourceAdmission + ?Sized>() -> usize {
    checkpoint_reply_bytes::<A, Infallible>()
        + size_of::<(&ScopedMemory<'_, A>, (u16, u8, StoredLiteralReplay))>()
}

fn replay_observed_literal<A: ResourceAdmission + ?Sized>(
    memory: &ScopedMemory<'_, A>,
    start: u16,
    replay: StoredLiteralReplay,
) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible>> {
    let offset = move || usize::from(start);
    if replay == StoredLiteralReplay::Local {
        match source_checkpoint_support_at::<A, Infallible>(memory, offset)? {
            ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
            ControlFlow::Continue(false) => {
                return Err(precision_wire_model::ProjectionError::MissingScratchCheckpoint.into());
            }
            ControlFlow::Continue(true) => {}
        }
    }
    // The literal reader checks the source before scanning, after scanning
    // and at return. The proved literal needs neither a scan result nor an emitter.
    if source_checkpoint_at::<A, Infallible>(memory, offset)?.is_break()
        || projection_checkpoint()?.is_break()
        || source_checkpoint_at::<A, Infallible>(memory, offset)?.is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    source_checkpoint_at::<A, Infallible>(memory, offset)
}

fn observed_validation_workspace<Root, A, const N: usize>() -> usize
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    let workspace = projected_member_reply_bytes::<A, Root::Error>()
        + StoredMemberValidation::<'_, '_, '_, '_, '_, A, Root::Error, N>::workspace_bytes();
    let continuation = size_of::<(
        &CanonicalStoredMembers<'_, '_, '_, '_, A, N>,
        &mut MemoryReservation<'_, '_, A>,
    )>();
    workspace.saturating_sub(continuation)
}

/// The same observed spans can be replayed through an ordinary view or through
/// the document and its concrete positions after the terminal view retires.
pub(super) trait ObservedFieldSource<'source, 'workspace, 'resources, A, const N: usize>
where
    A: ResourceAdmission + ?Sized,
{
    fn document(&self) -> &SourceDocument<'source, 'workspace, 'resources, A>;
    fn position(&self, index: usize) -> Option<SourcePosition>;
    fn workspace<Root: StoredObjectModel<N>>() -> usize;
}

impl<'source, 'workspace, 'resources, A, const N: usize>
    ObservedFieldSource<'source, 'workspace, 'resources, A, N>
    for &CanonicalStoredMembers<'_, 'source, 'workspace, 'resources, A, N>
where
    A: ResourceAdmission + ?Sized,
{
    fn document(&self) -> &SourceDocument<'source, 'workspace, 'resources, A> {
        self.document
    }

    fn position(&self, index: usize) -> Option<SourcePosition> {
        self.positions.get(index)
    }

    fn workspace<Root: StoredObjectModel<N>>() -> usize {
        observed_validation_workspace::<Root, A, N>()
    }
}

impl<'source, 'workspace, 'resources, A, Positions, const N: usize>
    ObservedFieldSource<'source, 'workspace, 'resources, A, N>
    for (
        &SourceDocument<'source, 'workspace, 'resources, A>,
        &Positions,
    )
where
    A: ResourceAdmission + ?Sized,
    Positions: PositionSlots<N>,
{
    fn document(&self) -> &SourceDocument<'source, 'workspace, 'resources, A> {
        self.0
    }

    fn position(&self, index: usize) -> Option<SourcePosition> {
        self.1.get(index)
    }

    fn workspace<Root: StoredObjectModel<N>>() -> usize {
        observed_terminal_workspace::<Root, A, Positions, N>()
    }
}

pub(super) fn observed_terminal_workspace<Root, A, Positions, const N: usize>() -> usize
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    Positions: PositionSlots<N>,
{
    let view = size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, N>>();
    let source = size_of::<(&SourceDocument<'_, '_, '_, A>, &Positions)>();
    projected_member_reply_bytes::<A, Root::Error>() + (view - source)
}

fn proved_observed_bounds<A: ResourceAdmission + ?Sized>(
    document: &SourceDocument<'_, '_, '_, A>,
    position: SourcePosition,
    available: usize,
) -> Option<(u16, u16)> {
    use super::resource_map::{observed_prefix_workspace, prove_prefix};
    if observed_prefix_workspace::<A>() > available {
        return None;
    }
    let start = u16::try_from(position.value()).ok()?;
    let bytes = document.bytes.get(usize::from(start)..)?;
    let width = prove_prefix(bytes, available.saturating_sub(size_of::<u16>()))?;
    Some((start, start.checked_add(width.get())?))
}

fn proved_observed_literal<A: ResourceAdmission + ?Sized>(
    document: &SourceDocument<'_, '_, '_, A>,
    position: SourcePosition,
    literal: super::StoredMemberLiteral,
    available: usize,
) -> Option<(u16, StoredLiteralReplay)> {
    if observed_literal_workspace::<A>() > available {
        return None;
    }
    let start = u16::try_from(position.value()).ok()?;
    let bytes = document.bytes.get(usize::from(start)..)?;
    if literal.reads_nonempty_scopes(bytes) {
        use super::output_scope::{
            OBSERVED_SCOPE_SCRATCH, observed_scope_tail, observed_scope_workspace,
        };
        let proof_bytes = available.saturating_sub(size_of::<(u16, u8, u16)>());
        if OBSERVED_SCOPE_SCRATCH > proof_bytes as u64
            || observed_scope_workspace::<A>() > available
        {
            return None;
        }
        let end = u16::try_from(document.bytes.len()).unwrap_or(u16::MAX);
        let tail = observed_scope_tail(document.bytes.get(usize::from(start)..usize::from(end))?)?;
        let end = end.checked_sub(u16::try_from(tail.len()).ok()?)?;
        return Some((start, StoredLiteralReplay::OutputScopes(end)));
    }
    let proof_bytes = available.saturating_sub(size_of::<(u16, u8)>());
    literal
        .prove_prefix(bytes, proof_bytes)
        .map(|replay| (start, replay))
}

pub(super) fn has_complete_observed_fields<Root, A, Positions, const N: usize>(
    document: &SourceDocument<'_, '_, '_, A>,
    positions: &Positions,
) -> bool
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
    Positions: PositionSlots<N>,
{
    // A partial proof never gets ahead of the ordinary cursor admission.
    // Prove the complete prefix without source or provider checkpoints.
    if document.checkpoint.is_some()
        || !document
            .memory
            .admission()
            .local_source_checkpoint_is_inert()
        || !Root::OBSERVED_SECOND_IDENTITY_BOUNDS
        || N > u8::MAX as usize
        || N.checked_sub(2) != Some(Root::OBSERVED_LITERALS.len())
        || positions.get(0).is_none()
    {
        return false;
    }
    if positions
        .get(1)
        .and_then(|position| {
            proved_observed_bounds(
                document,
                position,
                observed_terminal_workspace::<Root, A, Positions, N>(),
            )
        })
        .is_none()
    {
        return false;
    }
    let mut index = 2_u8;
    while usize::from(index) < N {
        let literal = Root::OBSERVED_LITERALS.get(usize::from(index - 2));
        if positions
            .get(usize::from(index))
            .zip(literal)
            .and_then(|(position, literal)| {
                proved_observed_literal(
                    document,
                    position,
                    *literal,
                    observed_terminal_workspace::<Root, A, Positions, N>(),
                )
            })
            .is_none()
        {
            return false;
        }
        index += 1;
    }
    true
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "the replay owns the source it ends"
)]
pub(super) fn replay_observed_fields<
    'source,
    'workspace,
    'resources: 'workspace,
    Root,
    A,
    Source,
    const N: usize,
>(
    source: Source,
    first_literal: bool,
) -> ModelFlow<u8, A::Error, Root::Error, EmissionError>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized + 'resources,
    Source: ObservedFieldSource<'source, 'workspace, 'resources, A, N>,
{
    let stopped = || {
        projection_checkpoint()
            .map(|flow| flow.is_break())
            .map_err(|source| ModelSourceError::Source {
                source: source.into(),
            })
    };
    if stopped()? {
        return Ok(ControlFlow::Break(()));
    }
    let mut index = if first_literal && let Some(first) = source.position(0) {
        let document = source.document();
        let check = move || {
            checkpoint(document, first.value())
                .map_err(|source| ModelSourceError::Source { source })
        };
        if stopped()?
            || check()?.is_break()
            || stopped()?
            || check()?.is_break()
            || check()?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        1_u8
    } else {
        0_u8
    };
    if index == 1
        && Root::OBSERVED_SECOND_IDENTITY_BOUNDS
        && let Some(bounds) = source.position(1).and_then(|position| {
            proved_observed_bounds(source.document(), position, Source::workspace::<Root>())
        })
    {
        if stopped()?
            || super::resource_map::replay_proved_prefix(source.document(), bounds)
                .map_err(|source| ModelSourceError::Source { source })?
                .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        index = 2;
    }
    if index == 2 && u8::try_from(N).is_ok() && source.document().checkpoint.is_none() {
        while usize::from(index) < N
            && let Some(literal) = Root::OBSERVED_LITERALS.get(usize::from(index - 2)).copied()
        {
            let Some((start, replay)) = source.position(usize::from(index)).and_then(|position| {
                proved_observed_literal(
                    source.document(),
                    position,
                    literal,
                    Source::workspace::<Root>(),
                )
            }) else {
                break;
            };
            if stopped()? {
                return Ok(ControlFlow::Break(()));
            }
            let projected = match replay {
                StoredLiteralReplay::OutputScopes(end) => {
                    super::output_scope::replay_observed_scope(source.document(), start, end)
                }
                _ => replay_observed_literal(source.document().memory, start, replay),
            }
            .map_err(|source| ModelSourceError::Source { source })?;
            if projected.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            index += 1;
        }
    }
    Ok(ControlFlow::Continue(index))
}

pub(super) fn validate_projected_fields<'workspace, 'resources, Root, A, const N: usize>(
    members: &CanonicalStoredMembers<'_, '_, 'workspace, 'resources, A, N>,
    frame: &mut MemoryReservation<'workspace, 'resources, A>,
    first_literal: bool,
) -> Result<Projection, ModelSourceError<A::Error, Root::Error, EmissionError>>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    let stopped = || {
        projection_checkpoint()
            .map(|flow| flow.is_break())
            .map_err(|source| ModelSourceError::Source {
                source: source.into(),
            })
    };
    let complete = replay_observed_fields::<Root, A, _, N>(members, first_literal)?;
    let ControlFlow::Continue(index) = complete else {
        return Ok(Projection::Stopped);
    };
    let index = usize::from(index);
    let mut validation = StoredMemberValidation {
        members,
        frame,
        index,
        domain: PhantomData,
    };
    while validation.index < N {
        if stopped()? {
            return Ok(Projection::Stopped);
        }
        match Root::validate_member(&mut validation)? {
            Some(Projection::Completed) => validation.index += 1,
            Some(Projection::Stopped) => return Ok(Projection::Stopped),
            None => {
                return Err(ModelSourceError::Visitor {
                    source: EmissionError::ReplayChanged,
                });
            }
        }
    }
    if stopped()? {
        return Ok(Projection::Stopped);
    }
    Ok(Projection::Completed)
}

pub(super) fn project_fields<Root, A, const N: usize>(
    members: &CanonicalStoredMembers<'_, '_, '_, '_, A, N>,
    mut emission: Option<(EmissionMode, &mut dyn EmissionSink)>,
) -> Result<Projection, ModelSourceError<A::Error, Root::Error, EmissionError>>
where
    Root: StoredObjectModel<N>,
    A: ResourceAdmission + ?Sized,
{
    fn writing<E: Error + 'static, D: Error + 'static>(
        result: Result<(), EmissionError>,
    ) -> Result<(), ModelSourceError<E, D, EmissionError>> {
        result.map_err(|source| ModelSourceError::Visitor { source })
    }
    let stopped = || {
        projection_checkpoint()
            .map(|flow| flow.is_break())
            .map_err(|source| ModelSourceError::Source {
                source: source.into(),
            })
    };
    if stopped()? {
        return Ok(Projection::Stopped);
    }
    if let Some((_, sink)) = emission.as_mut() {
        writing(sink.accept(b"{"))?;
    }
    let mut index = 0;
    while index < N {
        if stopped()? {
            return Ok(Projection::Stopped);
        }
        let projected = if let Some((mode, sink)) = emission.as_mut() {
            #[expect(
                clippy::indexing_slicing,
                reason = "the loop keeps the index below the member count"
            )]
            let name = Root::MEMBERS[index];
            let reservation = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>()
                .max(size_of::<MemoryReservation<'_, '_, A>>());
            let bytes = declared_member_workspace_bytes()
                .and_then(|bytes| {
                    precision_wire_model::checked_workspace_size(bytes, &[reservation])
                })
                .map_err(|source| ModelSourceError::Source {
                    source: source.into(),
                })?;
            let frame = members.memory().reserve(bytes);
            if stopped()? {
                return Ok(Projection::Stopped);
            }
            let name_frame = frame.map_err(|source| ModelSourceError::Source {
                source: SourceError::Admission {
                    offset: members
                        .positions
                        .get(index)
                        .map_or(members.document.span().start, SourcePosition::value),
                    source,
                },
            })?;
            writing(emit_declared_member_name(name, *mode, index == 0, *sink))?;
            drop(name_frame);
            if stopped()? {
                return Ok(Projection::Stopped);
            }
            let sink: &mut dyn EmissionSink = &mut **sink;
            Root::project_member(members, index, Some((*mode, sink)))?
        } else {
            Root::project_member(members, index, None)?
        };
        match projected {
            Some(Projection::Completed) => {}
            Some(Projection::Stopped) => return Ok(Projection::Stopped),
            None => {
                return Err(ModelSourceError::Visitor {
                    source: EmissionError::ReplayChanged,
                });
            }
        }
        index += 1;
    }
    if stopped()? {
        return Ok(Projection::Stopped);
    }
    if let Some((_, sink)) = emission.as_mut() {
        writing(sink.accept(b"}"))?;
        if stopped()? {
            return Ok(Projection::Stopped);
        }
    }
    Ok(Projection::Completed)
}
