use std::convert::Infallible;

use super::checked_storage_pieces::CheckedStoragePieces;
use super::common_storage_cursor::CommonStorageCursor;
use super::physical_occupancy::RegisterOccupancy;
use super::source_storage_pieces::SourceStoragePieces;
use super::stack_occupancy::{StackEntry, StackOccupancy};
use super::storage_overlap::StorageOverlap;
use super::storage_overlap_cursor::StorageOverlapCursor;
use super::storage_piece_traversal::StoragePieceTraversal;
use super::storage_source_field_error::StorageSourceFieldError;
use super::validation_buffer::ValidationBuffer;
use super::value_storage_fields::ValueStorageFields;
use super::verified_storage_pieces::VerifiedStoragePieces;
use super::{RegisterSlice, StorageError, StorageLocation, StoragePiece};
use nonempty::NonEmpty;
use precision_binary_model::BitCount;
use precision_wire_model::WireValue;
use serde::{Deserialize, Serialize};

/// Canonical known pieces of one value, retaining gaps as unavailable bits.
///
/// Pieces never overlap in value coordinates or within the same physical storage identity.
/// Logical x87 and MMX bank identities do not assert a physical alias mapping.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(
    try_from = "ValueStorageFields<Vec<StoragePiece>>",
    deny_unknown_fields
)]
pub struct ValueStorage {
    fields: ValueStorageFields<NonEmpty<StoragePiece>>,
}

impl std::fmt::Debug for ValueStorage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ValueStorage")
            .field("size", &self.fields.size)
            .field("pieces", &self.fields.pieces)
            .finish()
    }
}

impl Serialize for ValueStorage {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.fields.serialize(serializer)
    }
}

impl WireValue for ValueStorage {
    fn visit_root(
        &self,
        visitor: &mut ::precision_wire_model::NodeVisitor<'_>,
    ) -> ::std::ops::ControlFlow<()> {
        ::precision_wire_model::WireValue::visit_root(&self.fields, visitor)
    }
}

#[bon::bon]
impl ValueStorage {
    /// Copies canonical pieces while retaining the caller's admitted grants.
    ///
    /// # Errors
    /// Original admission or checkpoint refusal, or an admitted allocation failure.
    pub fn copy_checked<E, G>(
        &self,
        admit: &mut impl FnMut(usize, usize) -> Result<G, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<super::ScopedValueStorage<G>, super::CheckedStorageError<E>>
    where
        E: std::error::Error + 'static,
    {
        checkpoint().map_err(super::CheckedStorageError::Stopped)?;
        let frame = admit(1, size_of::<super::ScopedValueStorage<G>>())
            .map_err(super::CheckedStorageError::Stopped)?;
        let source = &self.fields.pieces;
        let backing = if source.tail.is_empty() {
            None
        } else {
            Some(
                admit(source.tail.len(), size_of::<StoragePiece>())
                    .map_err(super::CheckedStorageError::Stopped)?,
            )
        };
        let mut tail = Vec::new();
        tail.try_reserve_exact(source.tail.len())
            .map_err(super::CheckedStorageError::Allocation)?;
        for piece in &source.tail {
            checkpoint().map_err(super::CheckedStorageError::Stopped)?;
            tail.push(*piece);
        }
        Ok(super::ScopedValueStorage {
            value: Self {
                fields: ValueStorageFields {
                    size: self.fields.size,
                    pieces: NonEmpty {
                        head: source.head,
                        tail,
                    },
                },
            },
            _backing: backing,
            _frame: frame,
        })
    }

    /// Validate and canonicalize the known pieces of a nonempty value.
    ///
    /// # Errors
    ///
    /// [`StorageError`] for empty, overflowing, out-of-value or overlapping mappings.
    #[builder(finish_fn = build)]
    #[expect(
        clippy::unreachable,
        reason = "an owned slice has no checkpoint that could stop its traversal"
    )]
    pub fn new(size: BitCount, mut pieces: Vec<StoragePiece>) -> Result<Self, StorageError> {
        if size.get() == 0 {
            return Err(StorageError::ZeroValueSize);
        }
        pieces.sort_unstable();
        pieces.dedup();
        if validate_values(size, pieces.as_slice())?.is_break() {
            unreachable!("owned value traversal cannot stop");
        }
        if admit_registers(pieces.as_slice())?.is_break() {
            unreachable!("owned register traversal cannot stop");
        }
        let mut stack = StackOccupancy::default();
        for piece in &pieces {
            if let Some(entry) = stack_entry(*piece) {
                stack.push(entry);
            }
        }
        overlap_refusal(stack.first_overlap())?;
        drop(stack);
        Self::from_checked(size, pieces)
    }

    /// The value of pieces already validated in canonical order.
    fn from_checked(size: BitCount, pieces: Vec<StoragePiece>) -> Result<Self, StorageError> {
        Ok(Self {
            fields: ValueStorageFields {
                size,
                pieces: canonical_pieces(pieces).ok_or(StorageError::NoPieces)?,
            },
        })
    }
}
/// Value-coordinate checks of sorted pieces: each piece lies within the value, and no two pieces share a value bit.
///
/// # Errors
/// [`StorageError`] for a piece outside the value, an overflowing range, or an overlapping value bit.
fn validate_values<P: StoragePieceTraversal + ?Sized>(
    size: BitCount,
    pieces: &P,
) -> Result<std::ops::ControlFlow<()>, P::Error> {
    let mut previous: Option<(BitCount, u64)> = None;
    let projection = pieces.visit(&mut |piece| {
        let offset = piece.value_offset();
        let width = piece.location().size();
        let end =
            offset
                .get()
                .checked_add(width.get())
                .ok_or(StorageError::ValueRangeOverflow {
                    offset,
                    size: width,
                })?;
        if end > size.get() {
            return Err(StorageError::OutsideValue {
                offset,
                size: width,
                value_size: size,
            }
            .into());
        }
        if let Some((first, previous_end)) = previous
            && offset.get() < previous_end
            && first.get() < end
        {
            return Err(StorageError::OverlappingValuePieces {
                first,
                second: offset,
            }
            .into());
        }
        previous = Some((offset, end));
        Ok(std::ops::ControlFlow::Continue(()))
    })?;
    Ok(projection.into())
}

/// Register bits of the pieces through the fixed occupancy map, in value order.
///
/// # Errors
/// [`StorageError::OverlappingLocations`] for the first register bit that two pieces share.
fn admit_registers<P: StoragePieceTraversal + ?Sized>(
    pieces: &P,
) -> Result<std::ops::ControlFlow<()>, P::Error> {
    let mut registers = RegisterOccupancy::new();
    let mut index = 0;
    let projection = pieces.visit(&mut |piece| {
        if let StorageLocation::Register { slice } = piece.location()
            && registers.admit(slice).is_err()
        {
            // The occupied bit was set by an earlier piece, which therefore exists.
            let std::ops::ControlFlow::Continue(first) =
                earlier_register_occupant(pieces, index, slice)?
            else {
                return Ok(std::ops::ControlFlow::Break(()));
            };
            let first = first.unwrap_or(piece.location());
            return Err(StorageError::OverlappingLocations {
                first,
                second: piece.location(),
            }
            .into());
        }
        index += 1;
        Ok(std::ops::ControlFlow::Continue(()))
    })?;
    Ok(projection.into())
}

/// The stack range of a piece, or nothing for a register piece.
fn stack_entry(piece: StoragePiece) -> Option<StackEntry> {
    match piece.location() {
        StorageLocation::Register { .. } => None,
        StorageLocation::Stack { .. } => {
            let (_, start, end) = piece.location().physical_range();
            Some((start, end, piece.location()))
        }
    }
}

/// The refusal of the first overlapping stack pair, if any.
fn overlap_refusal(
    overlap: Option<(StorageLocation, StorageLocation)>,
) -> Result<(), StorageError> {
    match overlap {
        Some((first, second)) => Err(StorageError::OverlappingLocations { first, second }),
        None => Ok(()),
    }
}

/// The earlier piece whose register bits `slice` shares, if any.
fn earlier_register_occupant<P: StoragePieceTraversal + ?Sized>(
    pieces: &P,
    before: usize,
    slice: RegisterSlice,
) -> Result<std::ops::ControlFlow<(), Option<StorageLocation>>, P::Error> {
    let mut index = 0;
    let mut found = None;
    let mut local_stop = false;
    let projection = pieces.visit(&mut |piece| {
        if index == before {
            local_stop = true;
            return Ok(std::ops::ControlFlow::Break(()));
        }
        index += 1;
        let location = piece.location();
        if matches!(location, StorageLocation::Register { slice: earlier }
            if earlier.register() == slice.register()
                && earlier.offset().get() < slice.offset().get() + slice.size().get()
                && slice.offset().get() < earlier.offset().get() + earlier.size().get())
        {
            found = Some(location);
            local_stop = true;
            return Ok(std::ops::ControlFlow::Break(()));
        }
        Ok(std::ops::ControlFlow::Continue(()))
    })?;
    if pieces.checkpoint()?.is_break()
        || (projection == precision_wire_model::Projection::Stopped && !local_stop)
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    Ok(std::ops::ControlFlow::Continue(found))
}

fn canonical_pieces(
    pieces: impl IntoIterator<Item = StoragePiece>,
) -> Option<NonEmpty<StoragePiece>> {
    let mut canonical: Vec<StoragePiece> = Vec::new();
    for piece in pieces {
        if let Some(previous) = canonical.last_mut()
            && let Some(joined) = previous.joined(piece)
        {
            *previous = joined;
        } else {
            canonical.push(piece);
        }
    }
    NonEmpty::from_vec(canonical)
}

impl ValueStorage {
    /// Compares canonical storage while observing the caller's original checkpoint.
    ///
    /// # Errors
    /// The first checkpoint refusal.
    pub fn compare_checked<E>(
        &self,
        other: &Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<std::cmp::Ordering, E> {
        checkpoint()?;
        let size = self.size().cmp(&other.size());
        if size != std::cmp::Ordering::Equal {
            return Ok(size);
        }
        let mut left = self.pieces();
        let mut right = other.pieces();
        loop {
            checkpoint()?;
            match (left.next(), right.next()) {
                (Some(left), Some(right)) => {
                    let ordering = left.cmp(right);
                    if ordering != std::cmp::Ordering::Equal {
                        return Ok(ordering);
                    }
                }
                (None, None) => return Ok(std::cmp::Ordering::Equal),
                (None, Some(_)) => return Ok(std::cmp::Ordering::Less),
                (Some(_), None) => return Ok(std::cmp::Ordering::Greater),
            }
        }
    }

    /// Exact bit mappings shared by both assertions of the same-width value.
    ///
    /// Different widths or disjoint known mappings have no common storage assertion.
    #[must_use]
    pub fn common_known(&self, other: &Self) -> Option<Self> {
        if self.size() != other.size() {
            return None;
        }
        let mut cursor =
            CommonStorageCursor::new(self.fields.pieces.iter(), other.fields.pieces.iter());
        let common = std::iter::from_fn(move || {
            cursor
                .next_checked(&mut || Ok::<_, std::convert::Infallible>(()))
                .unwrap_or_else(|never| match never {})
        });
        Some(Self {
            fields: ValueStorageFields {
                size: self.size(),
                pieces: NonEmpty::from_vec(common.collect())?,
            },
        })
    }

    /// Retains common canonical storage under the original admission and checkpoint.
    ///
    /// # Errors
    /// Original admission or checkpoint refusal, count overflow or allocation failure.
    pub fn common_known_checked<E, G>(
        &self,
        other: &Self,
        admit: &mut impl FnMut(usize, usize) -> Result<G, E>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Option<super::ScopedValueStorage<G>>, super::CheckedStorageError<E>>
    where
        E: std::error::Error + 'static,
    {
        checkpoint().map_err(super::CheckedStorageError::Stopped)?;
        if self.size() != other.size() {
            return Ok(None);
        }
        let _workspace = admit(
            1,
            size_of::<CommonStorageCursor<'_>>()
                + size_of::<Option<StoragePiece>>()
                + size_of::<usize>(),
        )
        .map_err(super::CheckedStorageError::Stopped)?;
        let mut count = 0usize;
        let mut census =
            CommonStorageCursor::new(self.fields.pieces.iter(), other.fields.pieces.iter());
        while census
            .next_checked(checkpoint)
            .map_err(super::CheckedStorageError::Stopped)?
            .is_some()
        {
            count = count
                .checked_add(1)
                .ok_or(super::CheckedStorageError::CountOverflow)?;
        }
        if count == 0 {
            return Ok(None);
        }
        let frame = admit(1, size_of::<super::ScopedValueStorage<G>>())
            .map_err(super::CheckedStorageError::Stopped)?;
        let tail_count = count - 1;
        let backing = if tail_count == 0 {
            None
        } else {
            Some(
                admit(tail_count, size_of::<StoragePiece>())
                    .map_err(super::CheckedStorageError::Stopped)?,
            )
        };
        let mut tail = Vec::new();
        tail.try_reserve_exact(tail_count)
            .map_err(super::CheckedStorageError::Allocation)?;
        let mut cursor =
            CommonStorageCursor::new(self.fields.pieces.iter(), other.fields.pieces.iter());
        let head = cursor
            .next_checked(checkpoint)
            .map_err(super::CheckedStorageError::Stopped)?
            .ok_or(super::CheckedStorageError::InconsistentReplay)?;
        while let Some(piece) = cursor
            .next_checked(checkpoint)
            .map_err(super::CheckedStorageError::Stopped)?
        {
            if tail.len() == tail_count {
                return Err(super::CheckedStorageError::InconsistentReplay);
            }
            tail.push(piece);
        }
        if tail.len() != tail_count {
            return Err(super::CheckedStorageError::InconsistentReplay);
        }
        Ok(Some(super::ScopedValueStorage {
            value: Self {
                fields: ValueStorageFields {
                    size: self.fields.size,
                    pieces: NonEmpty { head, tail },
                },
            },
            _backing: backing,
            _frame: frame,
        }))
    }

    /// Whether equal value bits are assigned incompatible locations or widths.
    ///
    /// Unavailable bits do not contradict a known mapping.
    #[must_use]
    pub fn conflicts_with(&self, other: &Self) -> bool {
        self.size() != other.size() || self.overlaps(other).any(|overlap| !overlap.compatible)
    }

    /// Tests conflicting mappings while checking each pair of source pieces.
    ///
    /// # Errors
    /// The first checkpoint refusal.
    pub fn conflicts_with_checked<E>(
        &self,
        other: &Self,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<bool, E> {
        checkpoint()?;
        if self.size() != other.size() {
            return Ok(true);
        }
        let mut cursor =
            StorageOverlapCursor::new(self.fields.pieces.iter(), other.fields.pieces.iter());
        while let Some(overlap) = cursor.next_checked(checkpoint)? {
            if !overlap.compatible {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn overlaps<'a>(&'a self, other: &'a Self) -> impl Iterator<Item = StorageOverlap> + 'a {
        let mut cursor =
            StorageOverlapCursor::new(self.fields.pieces.iter(), other.fields.pieces.iter());
        std::iter::from_fn(move || {
            cursor
                .next_checked(&mut || Ok::<_, std::convert::Infallible>(()))
                .unwrap_or_else(|never| match never {})
        })
    }

    /// Complete width of the represented value, including unavailable bits.
    #[must_use]
    pub const fn size(&self) -> BitCount {
        self.fields.size
    }
    /// Canonical pieces ordered by value bit offset.
    pub fn pieces(&self) -> impl ExactSizeIterator<Item = &StoragePiece> {
        self.fields.pieces.iter()
    }
    /// Whether every value bit has a known location.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.pieces()
            .map(|piece| piece.location().size().get())
            .sum::<u64>()
            == self.size().get()
    }
}
impl TryFrom<ValueStorageFields<Vec<StoragePiece>>> for ValueStorage {
    type Error = StorageError;
    fn try_from(fields: ValueStorageFields<Vec<StoragePiece>>) -> Result<Self, Self::Error> {
        Self::builder()
            .size(fields.size)
            .pieces(fields.pieces)
            .build()
    }
}

/// Refusal of a streamed value storage: its fields, its canonical order, its mappings, or the pass scratch.
#[derive(Debug, thiserror::Error)]
pub enum ValueStorageSourceError {
    /// The value storage fields are not a valid declaration.
    #[error("value storage source fields are invalid")]
    Fields(
        #[source]
        <ValueStorageFields<Vec<StoragePiece>> as precision_wire_model::SourceModel>::Error,
    ),
    /// The pieces are not in canonical order: sorted, with no joinable adjacent pair.
    #[error("value storage source pieces are out of canonical order")]
    Order(#[from] precision_wire_model::CanonicalSequenceError),
    /// The pieces are not a valid mapping of the value.
    #[error("value storage source mapping is invalid")]
    Storage(#[from] StorageError),
    /// Model validation found pieces outside canonical order.
    #[error("value storage validation found noncanonical pieces")]
    ValidationOrder(#[source] precision_wire_model::CanonicalSequenceError),
    /// Model validation rejected the storage mapping.
    #[error("value storage validation rejected its mapping")]
    ValidationStorage(#[source] StorageError),
    /// Constructed pieces are not in canonical order.
    #[error("constructed value storage pieces are out of canonical order")]
    ConstructedOrder(#[source] precision_wire_model::CanonicalSequenceError),
    /// Constructed pieces do not form a valid mapping.
    #[error("constructed value storage mapping is invalid")]
    ConstructedStorage(#[source] StorageError),
    /// The pass refused retained validation workspace.
    #[error("value storage source scratch refused")]
    Scratch(#[from] precision_wire_model::ScratchRefusal),
    /// The allocator refused admitted validation workspace.
    #[error("could not allocate value storage validation workspace")]
    Allocation(#[source] std::collections::TryReserveError),
    /// Original projection protocol failure.
    #[error("value storage projection failed")]
    Projection(#[source] precision_wire_model::ProjectionError),
    /// Original fixed-piece source or sequence-protocol failure during replay.
    #[error("value storage source piece replay failed")]
    Pieces(
        #[source]
        precision_wire_model::CollectionSourceError<
            <StoragePiece as precision_wire_model::SourceModel>::Error,
        >,
    ),
    /// Original field replay or collection-protocol failure.
    #[error("value storage source field replay failed")]
    Replay(#[source] precision_wire_model::CollectionSourceError<StorageSourceFieldError>),
    /// The declaration did not replay its validated structural form.
    #[error("value storage source root replay has an invalid shape")]
    ReplayShape(#[source] precision_wire_model::SourceShapeError),
    /// The validated declaration did not replay a required member.
    #[error("value storage source did not replay member {member}")]
    MissingReplay {
        /// Required model member.
        member: &'static str,
    },
}

const SIZE_MEMBER: &str = "size";
pub(super) const PIECES_MEMBER: &str = "pieces";
const SIZE_POSITION: usize = 0;
const PIECES_POSITION: usize = 1;

fn constructed_failure(source: ValueStorageSourceError) -> ValueStorageSourceError {
    match source {
        ValueStorageSourceError::Order(source) => ValueStorageSourceError::ConstructedOrder(source),
        ValueStorageSourceError::Storage(source) => {
            ValueStorageSourceError::ConstructedStorage(source)
        }
        source => source,
    }
}

pub(super) fn validation_failure(source: ValueStorageSourceError) -> ValueStorageSourceError {
    match source {
        ValueStorageSourceError::Order(source) => ValueStorageSourceError::ValidationOrder(source),
        ValueStorageSourceError::Storage(source) => {
            ValueStorageSourceError::ValidationStorage(source)
        }
        source => source,
    }
}

pub(super) type StorageFailure = std::cell::RefCell<Option<ValueStorageSourceError>>;

type StorageSizeCallbackState<'call, 'account> = (
    &'call precision_wire_model::ModelOperation<'call, 'account, 'call, ValueStorageSourceError>,
    &'call mut Option<BitCount>,
    &'call precision_wire_model::TypedFailureCapture,
    &'call StorageFailure,
);

fn storage_size_callback<'call, 'account: 'call>(
    (operation, size, capture, failure): StorageSizeCallbackState<'call, 'account>,
) -> impl FnMut(
    usize,
    precision_wire_model::SourceOccurrence<'_>,
    precision_wire_model::SourceNode<'_>,
) -> Result<std::ops::ControlFlow<()>, Infallible>
+ 'call {
    move |index, _, node| {
        use precision_wire_model::SourceConstruction;
        // TODO: Admit the indexed mapper and child result before constructing them.
        let value = match operation.with_child(
            |source| {
                ValueStorageSourceError::Replay(
                    precision_wire_model::CollectionSourceError::Element {
                        index,
                        source: StorageSourceFieldError::Size(source),
                    },
                )
            },
            |child| BitCount::construct_direct(child, node),
        ) {
            Ok(std::ops::ControlFlow::Continue(value)) => value,
            Ok(std::ops::ControlFlow::Break(())) => return Ok(std::ops::ControlFlow::Break(())),
            Err(source) => {
                retain_storage_failure(capture, failure, source);
                return Ok(std::ops::ControlFlow::Break(()));
            }
        };
        if value.get() == 0 {
            retain_storage_failure(
                capture,
                failure,
                ValueStorageSourceError::ValidationStorage(StorageError::ZeroValueSize),
            );
            return Ok(std::ops::ControlFlow::Break(()));
        }
        *size = Some(value);
        Ok(std::ops::ControlFlow::Continue(()))
    }
}

pub(super) fn retain_storage_failure(
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &StorageFailure,
    source: ValueStorageSourceError,
) {
    capture.retain_failure(failure, || source, ValueStorageSourceError::Projection);
}

fn retain_member_failure(
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &StorageFailure,
    source: ValueStorageSourceError,
) {
    if capture.owns_stop() && failure.borrow().is_none() {
        *failure.borrow_mut() = Some(source);
    } else {
        retain_storage_failure(capture, failure, source);
    }
}

fn callback_storage_sizes<State, Callback>(
    _: impl FnOnce(State) -> Callback,
) -> Result<(u64, u64), precision_wire_model::ProjectionError> {
    const {
        let setup = precision_wire_model::checked_workspace_size(
            0,
            &[size_of::<State>(), size_of::<fn(State) -> Callback>()],
        );
        let resident = precision_wire_model::checked_workspace_size(0, &[size_of::<Callback>()]);
        match (setup, resident) {
            (Ok(setup), Ok(resident)) => Ok((setup, resident)),
            (Err(source), _) | (_, Err(source)) => Err(source),
        }
    }
}

type StoragePiecesCallbackState<'call, 'account> = (
    &'call precision_wire_model::ModelOperation<'call, 'account, 'call, ValueStorageSourceError>,
    BitCount,
    &'call precision_wire_model::TypedFailureCapture,
    &'call StorageFailure,
    &'call mut bool,
);

fn storage_pieces_callback<'call, 'account: 'call>(
    (operation, size, capture, failure, visited): StoragePiecesCallbackState<'call, 'account>,
) -> impl FnMut(
    usize,
    precision_wire_model::SourceOccurrence<'_>,
    precision_wire_model::SourceNode<'_>,
) -> Result<std::ops::ControlFlow<()>, Infallible>
+ 'call {
    move |index, _, node| {
        *visited = true;
        let precision_wire_model::SourceNode::Sequence(sequence) = node else {
            retain_storage_failure(
                capture,
                failure,
                ValueStorageSourceError::Replay(
                    precision_wire_model::CollectionSourceError::Element {
                        index,
                        source: StorageSourceFieldError::Pieces(
                            precision_wire_model::SourceShapeError::Mismatch {
                                expected: precision_wire_model::SourceShape::Sequence,
                                found: node.shape(),
                            },
                        ),
                    },
                ),
            );
            return Ok(std::ops::ControlFlow::Break(()));
        };
        // TODO: Admit the source-piece adapter and its handoff before construction.
        let context = operation.context();
        let pieces = SourceStoragePieces {
            sequence,
            context: *context,
            operation,
            capture,
            failure,
        };
        match validate_source_pieces(context, size, &pieces, capture, failure) {
            Ok(flow) => Ok(flow),
            Err(source) => {
                retain_storage_failure(capture, failure, validation_failure(source));
                Ok(std::ops::ControlFlow::Break(()))
            }
        }
    }
}

fn visit_storage_member(
    context: &precision_wire_model::SourceContext<'_>,
    source: precision_wire_model::SourceNode<'_>,
    member: &'static str,
    position: usize,
    capture: &precision_wire_model::TypedFailureCapture,
    mut visitor: &mut (
             impl FnMut(
        usize,
        precision_wire_model::SourceOccurrence<'_>,
        precision_wire_model::SourceNode<'_>,
    ) -> Result<std::ops::ControlFlow<()>, Infallible>
             + ?Sized
         ),
) -> Result<std::ops::ControlFlow<()>, ValueStorageSourceError> {
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let outcome = precision_wire_model::visit_source_field_occurrences_in_with_capture(
        context,
        source,
        member,
        position,
        &mut visitor,
        capture,
    )
    .map_err(|source| match source {
        precision_wire_model::SourceFieldVisitError::Shape(source) => {
            ValueStorageSourceError::ReplayShape(source)
        }
        precision_wire_model::SourceFieldVisitError::Occurrences(source) => {
            ValueStorageSourceError::Replay(match source {
                precision_wire_model::CollectionSourceError::Projection { index, source } => {
                    precision_wire_model::CollectionSourceError::Projection { index, source }
                }
                precision_wire_model::CollectionSourceError::Producer(source) => {
                    precision_wire_model::CollectionSourceError::Producer(source)
                }
                precision_wire_model::CollectionSourceError::Element { source, .. } => {
                    match source {}
                }
            })
        }
    })?;
    Ok(outcome.into())
}

fn validate_source(
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
    source: precision_wire_model::SourceNode<'_>,
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &StorageFailure,
) -> Result<std::ops::ControlFlow<(), BitCount>, ValueStorageSourceError> {
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let (size_setup, size_resident) =
        callback_storage_sizes::<StorageSizeCallbackState<'_, '_>, _>(storage_size_callback)
            .map_err(ValueStorageSourceError::Projection)?;
    let (pieces_setup, pieces_resident) =
        callback_storage_sizes::<StoragePiecesCallbackState<'_, '_>, _>(storage_pieces_callback)
            .map_err(ValueStorageSourceError::Projection)?;
    let bytes = precision_wire_model::checked_workspace_size(
        size_resident.max(pieces_resident),
        &[
            size_of::<Option<BitCount>>(),
            size_of::<bool>(),
            size_of::<Result<std::ops::ControlFlow<()>, Infallible>>(),
            size_of::<
                Result<
                    precision_wire_model::Projection,
                    precision_wire_model::SourceFieldVisitError<Infallible>,
                >,
            >(),
            size_of::<Result<std::ops::ControlFlow<(), BitCount>, ValueStorageSourceError>>(),
            size_of::<
                Result<
                    std::ops::ControlFlow<(), std::ops::ControlFlow<(), BitCount>>,
                    ValueStorageSourceError,
                >,
            >(),
            size_of::<(
                &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
                precision_wire_model::SourceNode<'_>,
                &precision_wire_model::TypedFailureCapture,
                &StorageFailure,
                u64,
                u64,
            )>(),
            size_of::<
                &mut dyn FnMut(
                    usize,
                    precision_wire_model::SourceOccurrence<'_>,
                    precision_wire_model::SourceNode<'_>,
                ) -> Result<std::ops::ControlFlow<()>, Infallible>,
            >(),
        ],
    )
    .map_err(ValueStorageSourceError::Projection)?;
    let context = operation.context();
    let outcome = context.with_local_scratch(
        bytes,
        || {
            if context
                .checkpoint()
                .map_err(ValueStorageSourceError::Projection)?
                .is_break()
            {
                return Ok(std::ops::ControlFlow::Break(()));
            }
            Ok(
                match validate_storage_members(
                    operation,
                    source,
                    capture,
                    failure,
                    (size_setup, pieces_setup),
                ) {
                    Ok(flow) => flow,
                    Err(source) => {
                        retain_storage_failure(capture, failure, validation_failure(source));
                        std::ops::ControlFlow::Break(())
                    }
                },
            )
        },
        |source| match source {
            precision_wire_model::ProjectionError::Scratch(source) => source.into(),
            source => ValueStorageSourceError::Projection(source),
        },
    )?;
    Ok(outcome
        .continue_value()
        .unwrap_or(std::ops::ControlFlow::Break(())))
}

fn validate_storage_members(
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
    source: precision_wire_model::SourceNode<'_>,
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &StorageFailure,
    (size_setup, pieces_setup): (u64, u64),
) -> Result<std::ops::ControlFlow<(), BitCount>, ValueStorageSourceError> {
    let context = operation.context();
    let mut size = None;
    let setup = context.reserve(1, size_setup)?;
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let mut callback = storage_size_callback((operation, &mut size, capture, failure));
    drop(setup);
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let outcome = match visit_storage_member(
        context,
        source,
        SIZE_MEMBER,
        SIZE_POSITION,
        capture,
        &mut callback,
    ) {
        Ok(outcome) => outcome,
        Err(source) => {
            retain_member_failure(capture, failure, validation_failure(source));
            drop(callback);
            return Ok(std::ops::ControlFlow::Break(()));
        }
    };
    drop(callback);
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    if outcome.is_break() {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let size = size.ok_or(ValueStorageSourceError::MissingReplay {
        member: SIZE_MEMBER,
    })?;
    let mut visited = false;
    let setup = context.reserve(1, pieces_setup)?;
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let mut callback = storage_pieces_callback((operation, size, capture, failure, &mut visited));
    drop(setup);
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let outcome = match visit_storage_member(
        context,
        source,
        PIECES_MEMBER,
        PIECES_POSITION,
        capture,
        &mut callback,
    ) {
        Ok(outcome) => outcome,
        Err(source) => {
            retain_member_failure(capture, failure, validation_failure(source));
            drop(callback);
            return Ok(std::ops::ControlFlow::Break(()));
        }
    };
    drop(callback);
    if failure.borrow().is_some() {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    if outcome.is_break() {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    if !visited {
        return Err(ValueStorageSourceError::MissingReplay {
            member: PIECES_MEMBER,
        });
    }
    Ok(std::ops::ControlFlow::Continue(size))
}

fn validate_source_pieces(
    context: &precision_wire_model::SourceContext<'_>,
    size: BitCount,
    pieces: &SourceStoragePieces<'_, '_, '_, '_, '_>,
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &StorageFailure,
) -> Result<std::ops::ControlFlow<()>, ValueStorageSourceError> {
    // TODO: Admit the deferred order verdict through all later validation and release.
    let std::ops::ControlFlow::Continue((count, order_failure)) = validate_piece_order(pieces)?
    else {
        return Ok(std::ops::ControlFlow::Break(()));
    };
    if let Some(order_failure) = order_failure {
        return validate_noncanonical_replay(
            context,
            size,
            pieces,
            count,
            order_failure,
            capture,
            failure,
        );
    }
    if validate_values(size, pieces)?.is_break() {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    // TODO: Select reservation refusal before its original-account cleanup.
    let registers = RegisterOccupancy::reserve(context)?;
    match admit_registers(pieces) {
        Ok(std::ops::ControlFlow::Continue(())) => {}
        Ok(std::ops::ControlFlow::Break(())) => return Ok(std::ops::ControlFlow::Break(())),
        Err(source) => {
            retain_storage_failure(capture, failure, validation_failure(source));
            return Ok(std::ops::ControlFlow::Break(()));
        }
    }
    drop(registers);
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    if validate_source_stack(context, pieces, |source| {
        retain_storage_failure(capture, failure, validation_failure(source));
        Ok(std::ops::ControlFlow::Break(()))
    })?
    .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    if count == 0 {
        return Err(StorageError::NoPieces.into());
    }
    Ok(std::ops::ControlFlow::Continue(()))
}

/// Bytes a replay holds while it observes the pieces again and orders them.
fn noncanonical_replay_bytes() -> Result<u64, precision_wire_model::ProjectionError> {
    use precision_wire_model::{
        CanonicalSequenceError, Projection, ScratchGrant, ScratchRefusal, checked_workspace_size,
    };
    use std::ops::ControlFlow;

    checked_workspace_size(
        0,
        &[
            size_of::<ValidationBuffer<'_, StoragePiece>>(),
            size_of::<precision_wire_model::CanonicalSequence<StoragePiece>>(),
            size_of::<Option<CanonicalSequenceError>>(),
            size_of::<(usize, CanonicalSequenceError)>(),
            size_of::<bool>(),
            size_of::<Vec<StoragePiece>>(),
            size_of::<StoragePiece>(),
            size_of::<StackOccupancy<'_>>(),
            size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
            size_of::<ScratchGrant<'_>>(),
            size_of::<Result<Projection, ValueStorageSourceError>>(),
            size_of::<Result<ControlFlow<()>, ValueStorageSourceError>>(),
        ],
    )
}

/// Admits the registers, then the stack, of the pieces observed again; a refusal is reported through `report`.
///
/// `Continue` says that both are admitted.
fn admit_observed_pieces(
    context: &precision_wire_model::SourceContext<'_>,
    pieces: &CheckedStoragePieces<'_, '_>,
    report: impl Fn(
        ValueStorageSourceError,
    ) -> Result<std::ops::ControlFlow<()>, ValueStorageSourceError>
    + Copy,
) -> Result<std::ops::ControlFlow<()>, ValueStorageSourceError> {
    use precision_wire_model::projection_checkpoint;
    use std::ops::ControlFlow;

    let registers = RegisterOccupancy::reserve(context);
    if projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let registers = registers?;
    match admit_registers(pieces) {
        Ok(ControlFlow::Continue(())) => {}
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(source) => return report(source),
    }
    drop(registers);
    if projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
        || validate_source_stack(context, pieces, report)?.is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(()))
}

/// Resolves semantic precedence on a fresh observation after the source has already failed strict order.
fn validate_noncanonical_replay(
    context: &precision_wire_model::SourceContext<'_>,
    size: BitCount,
    source: &SourceStoragePieces<'_, '_, '_, '_, '_>,
    original_count: usize,
    original_order: precision_wire_model::CanonicalSequenceError,
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &StorageFailure,
) -> Result<std::ops::ControlFlow<()>, ValueStorageSourceError> {
    use precision_wire_model::{Projection, projection_checkpoint};
    use std::ops::ControlFlow;

    let bytes = noncanonical_replay_bytes().map_err(ValueStorageSourceError::Projection)?;
    let workspace = context.reserve(1, bytes);
    if projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _workspace = workspace?;
    let mut replay = ValidationBuffer::new();
    let mut sort_scope = None;
    let stable = source.sequence.has_stable_elements();
    let report = |source| {
        let source = if stable {
            validation_failure(source)
        } else {
            source
        };
        retain_storage_failure(capture, failure, source);
        Ok(ControlFlow::Break(()))
    };
    let result = (|| {
        if source.visit(&mut |piece| replay.push_charged(context, piece, report))?
            == Projection::Stopped
        {
            return Ok(ControlFlow::Break(()));
        }
        let ControlFlow::Continue(observed) = validate_piece_order(&CheckedStoragePieces {
            pieces: &replay.entries,
            context,
        })?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if observed != (original_count, Some(original_order)) {
            retain_storage_failure(
                capture,
                failure,
                ValueStorageSourceError::Order(original_order),
            );
            return Ok(ControlFlow::Break(()));
        }
        // All semantic phases below use only this newly observed sequence.
        let ControlFlow::Continue(scope) = ValidationBuffer::<StoragePiece>::admit_sort(context)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        sort_scope = Some(scope);
        if ValidationBuffer::sort_charged(context, &mut replay.entries)?.is_break()
            || ValidationBuffer::deduplicate_charged(context, &mut replay.entries)?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        drop(sort_scope.take());
        if context
            .checkpoint()
            .map_err(ValueStorageSourceError::Projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let pieces = CheckedStoragePieces {
            pieces: &replay.entries,
            context,
        };
        if validate_values(size, &pieces)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if admit_observed_pieces(context, &pieces, report)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        report(ValueStorageSourceError::Order(original_order))
    })();
    let result = match result {
        Err(source) => report(source),
        Ok(flow) => Ok(flow),
    };
    drop(sort_scope);
    result
}

fn validate_piece_order<P: StoragePieceTraversal + ?Sized>(
    pieces: &P,
) -> Result<
    std::ops::ControlFlow<(), (usize, Option<precision_wire_model::CanonicalSequenceError>)>,
    ValueStorageSourceError,
>
where
    ValueStorageSourceError: From<P::Error>,
{
    let mut order = precision_wire_model::CanonicalSequence::new();
    let mut count = 0;
    let projection = pieces.visit(&mut |piece| {
        order.admit_related(piece, |previous, next| {
            *previous < *next && previous.joined(*next).is_none()
        });
        count += 1;
        Ok(std::ops::ControlFlow::Continue(()))
    })?;
    if projection == precision_wire_model::Projection::Stopped {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    Ok(std::ops::ControlFlow::Continue((
        count,
        order.finish().err(),
    )))
}

fn validate_source_stack<P: StoragePieceTraversal + ?Sized>(
    context: &precision_wire_model::SourceContext<'_>,
    pieces: &P,
    report: impl FnOnce(
        ValueStorageSourceError,
    ) -> Result<std::ops::ControlFlow<()>, ValueStorageSourceError>,
) -> Result<std::ops::ControlFlow<()>, ValueStorageSourceError>
where
    ValueStorageSourceError: From<P::Error>,
{
    // TODO: Admit the reporter and its result across stack retirement.
    let mut stack = StackOccupancy::default();
    let mut sort_scope = None;
    let mut report = Some(report);
    let outcome = (|| {
        let mut selected = None;
        let projection = pieces.visit(&mut |piece| {
            if selected.is_some() {
                return Ok(std::ops::ControlFlow::Break(()));
            }
            if let Some(entry) = stack_entry(piece) {
                match stack.push_charged(context, entry, |source| {
                    #[expect(
                        clippy::expect_used,
                        reason = "the closure ends the traversal on its first report"
                    )]
                    let report = report.take().expect("stack failure is reported once");
                    selected = Some(report(source));
                    Ok(std::ops::ControlFlow::Break(()))
                }) {
                    Ok(flow) => return Ok(flow),
                    Err(source) => {
                        selected = Some(Err(source));
                        return Ok(std::ops::ControlFlow::Break(()));
                    }
                }
            }
            Ok(std::ops::ControlFlow::Continue(()))
        });
        if let Some(selected) = selected {
            return selected;
        }
        let projection = projection?;
        if projection == precision_wire_model::Projection::Stopped {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        let std::ops::ControlFlow::Continue(scope) = stack.admit_comparison(context)? else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        sort_scope = scope;
        let std::ops::ControlFlow::Continue(overlap) = stack.first_overlap_charged(context)? else {
            return Ok(std::ops::ControlFlow::Break(()));
        };
        overlap_refusal(overlap)?;
        Ok(std::ops::ControlFlow::Continue(()))
    })();
    let outcome = match outcome {
        Ok(flow) => Ok(flow),
        Err(source) => match report.take() {
            Some(report) => report(source),
            None => Err(source),
        },
    };
    drop(sort_scope);
    outcome
}

fn validate_constructed_stack(
    context: &precision_wire_model::SourceContext<'_>,
    pieces: &CheckedStoragePieces<'_, '_>,
) -> Result<std::ops::ControlFlow<()>, ValueStorageSourceError> {
    use precision_wire_model::{ProjectionError, TypedFailureBoundaryError, TypedFailureCapture};
    use std::ops::ControlFlow;

    let bytes = const {
        precision_wire_model::checked_workspace_size(
            0,
            &[
                size_of::<TypedFailureCapture>(),
                size_of::<StorageFailure>(),
                size_of::<StackOccupancy<'_>>(),
                size_of::<Result<ControlFlow<()>, ValueStorageSourceError>>(),
                size_of::<
                    Result<ControlFlow<()>, TypedFailureBoundaryError<ValueStorageSourceError>>,
                >(),
                size_of::<Option<precision_wire_model::ScratchGrant<'_>>>(),
                size_of::<precision_wire_model::ScratchGrant<'_>>(),
            ],
        )
    }
    .map_err(ValueStorageSourceError::Projection)?;
    let workspace = context.reserve(1, bytes);
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _workspace = workspace?;
    precision_wire_model::with_typed_failure_scope(|capture| {
        let failure = StorageFailure::new(None);
        let outcome = validate_source_stack(context, pieces, |source| {
            retain_storage_failure(capture, &failure, constructed_failure(source));
            Ok(ControlFlow::Break(()))
        });
        match failure.into_inner() {
            Some(source) => Err(source),
            None => outcome,
        }
    })
    .map_err(|source| match source {
        TypedFailureBoundaryError::Operation(source) => source,
        TypedFailureBoundaryError::Unreported => {
            ValueStorageSourceError::Projection(ProjectionError::UnreportedTypedFailure)
        }
    })
}

type StorageValidationState<'call, 'account, 'source> = (
    &'call precision_wire_model::ModelOperation<'call, 'account, 'call, ValueStorageSourceError>,
    precision_wire_model::SourceNode<'source>,
    &'call precision_wire_model::TypedFailureCapture,
    &'call StorageFailure,
);

fn storage_source_validator<'call, 'account: 'call, 'source: 'call>(
    (operation, source, capture, failure): StorageValidationState<'call, 'account, 'source>,
) -> impl FnMut() -> std::ops::ControlFlow<()> + 'call {
    move || validated_storage_size(operation, source, capture, failure).map_continue(|_| ())
}

fn validated_storage_size(
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
    source: precision_wire_model::SourceNode<'_>,
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &StorageFailure,
) -> std::ops::ControlFlow<(), BitCount> {
    use std::ops::ControlFlow;

    match validate_source(operation, source, capture, failure) {
        Ok(ControlFlow::Continue(size)) => match precision_wire_model::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => ControlFlow::Continue(size),
            Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
            Err(source) => {
                retain_storage_failure(
                    capture,
                    failure,
                    ValueStorageSourceError::Projection(source),
                );
                ControlFlow::Break(())
            }
        },
        Ok(ControlFlow::Break(())) => ControlFlow::Break(()),
        Err(source) => {
            retain_storage_failure(capture, failure, validation_failure(source));
            ControlFlow::Break(())
        }
    }
}

type StorageOperationState<'call, 'account, 'source, 'visitor> = (
    &'call precision_wire_model::ModelOperation<'call, 'account, 'call, ValueStorageSourceError>,
    precision_wire_model::SourceNode<'source>,
    &'call mut precision_wire_model::ModelVisitor<'visitor>,
    &'call precision_wire_model::ScratchGrant<'account>,
    precision_wire_model::ScratchGrant<'account>,
);

fn project_storage_captured(
    capture: &precision_wire_model::TypedFailureCapture,
    (operation, source, visitor, _frame, setup): StorageOperationState<'_, '_, '_, '_>,
) -> Result<precision_wire_model::Projection, ValueStorageSourceError> {
    let failure = StorageFailure::new(None);
    let mut validate = storage_source_validator((operation, source, capture, &failure));
    drop(setup);
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(precision_wire_model::Projection::Stopped);
    }
    project_storage_selected(
        operation,
        source,
        visitor,
        capture,
        &failure,
        Some(&mut validate),
    )
}

fn project_storage_selected(
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
    source: precision_wire_model::SourceNode<'_>,
    visitor: &mut precision_wire_model::ModelVisitor<'_>,
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &StorageFailure,
    validate: Option<&mut dyn FnMut() -> std::ops::ControlFlow<()>>,
) -> Result<precision_wire_model::Projection, ValueStorageSourceError> {
    // TODO: Admit the child mapper and its returned result under the original context.
    let projected = match operation.with_child(ValueStorageSourceError::Fields, |child|
        <ValueStorageFields<Vec<StoragePiece>> as precision_wire_model::SourceModel>::with_source_before_delivery(
            child, source, validate, visitor,
        ).map(std::ops::ControlFlow::Continue)
    ) {
        Ok(std::ops::ControlFlow::Continue(projection)) => Some(projection),
        Ok(std::ops::ControlFlow::Break(())) => Some(precision_wire_model::Projection::Stopped),
        Err(source) => {
            retain_storage_failure(capture, failure, source);
            None
        }
    };
    let selected = failure.borrow_mut().take();
    if let Some(source) = selected {
        return Err(source);
    }
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(precision_wire_model::Projection::Stopped);
    }
    Ok(projected.unwrap_or(precision_wire_model::Projection::Stopped))
}

/// Proves the declaration on its original provider before ABI state or a delivery view exists.
fn prove_storage_declaration(
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
    source: precision_wire_model::SourceNode<'_>,
) -> Result<std::ops::ControlFlow<()>, ValueStorageSourceError> {
    use precision_wire_model::{
        ModelOperation, Projection, ProjectionError, SourceModel, TypedFailureCapture,
        checked_workspace_size, projection_checkpoint,
    };
    use std::ops::ControlFlow;

    type Fields = ValueStorageFields<Vec<StoragePiece>>;
    type FieldError = <Fields as SourceModel>::Error;
    type FieldReply<T> = Result<T, FieldError>;
    type StorageReply<T> = Result<T, ValueStorageSourceError>;

    let result_bytes = size_of::<FieldReply<Projection>>()
        .max(size_of::<FieldReply<ControlFlow<(), Projection>>>())
        + size_of::<StorageReply<ControlFlow<(), Projection>>>();
    let bytes = checked_workspace_size(
        result_bytes as u64,
        &[
            size_of::<Option<TypedFailureCapture>>(),
            size_of::<(
                &ModelOperation<'_, '_, '_, ValueStorageSourceError>,
                precision_wire_model::SourceNode<'_>,
            )>(),
            size_of::<bool>(),
            size_of::<&mut bool>(),
            size_of::<StorageReply<ControlFlow<(), ControlFlow<()>>>>(),
        ],
    )
    .map_err(ValueStorageSourceError::Projection)?;
    operation.with_local_construction(
        bytes,
        |_| {
            let mut declared = false;
            let mut stop_at_declaration = || {
                declared = true;
                ControlFlow::Break(())
            };
            let ControlFlow::Continue(_) =
                operation.with_child(ValueStorageSourceError::Fields, |child| {
                    Fields::with_source_before_delivery(
                        child,
                        source,
                        Some(&mut stop_at_declaration),
                        &mut |_| ControlFlow::Break(()),
                    )
                    .map(ControlFlow::Continue)
                })?
            else {
                return Ok(ControlFlow::Break(()));
            };
            if !declared
                || projection_checkpoint()
                    .map_err(ValueStorageSourceError::Projection)?
                    .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            Ok(ControlFlow::Continue(()))
        },
        ValueStorageSourceError::Projection,
        || ValueStorageSourceError::Projection(ProjectionError::UnreportedTypedFailure),
    )
}

fn deliver_verified_storage(
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
    object: &precision_wire_model::SourceObject<'_>,
    size: BitCount,
    visitor: &mut precision_wire_model::ModelVisitor<'_>,
    capture: &precision_wire_model::TypedFailureCapture,
    failure: &StorageFailure,
) -> Result<precision_wire_model::Projection, ValueStorageSourceError> {
    use precision_wire_model::{Projection, checked_workspace_size};

    let bytes = checked_workspace_size(
        0,
        &[
            size_of::<ValueStorageFields<VerifiedStoragePieces<'_, '_, '_, '_, '_>>>(),
            size_of::<Result<Projection, ValueStorageSourceError>>(),
            size_of::<Result<std::ops::ControlFlow<(), Projection>, ValueStorageSourceError>>(),
            size_of::<(
                &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
                &precision_wire_model::SourceObject<'_>,
                BitCount,
                &mut precision_wire_model::ModelVisitor<'_>,
                &precision_wire_model::TypedFailureCapture,
                &StorageFailure,
            )>(),
        ],
    )
    .map_err(ValueStorageSourceError::Projection)?;
    let projected = operation.context().with_local_scratch(
        bytes,
        || {
            let fields = ValueStorageFields {
                size,
                pieces: VerifiedStoragePieces {
                    object,
                    operation,
                    capture,
                    failure,
                },
            };
            let outcome = visitor(&fields);
            let selected = failure.borrow_mut().take();
            match selected {
                Some(source) => Err(source),
                None => Ok(outcome.into()),
            }
        },
        ValueStorageSourceError::Projection,
    )?;
    Ok(projected.continue_value().unwrap_or(Projection::Stopped))
}

/// Streamed construction: the canonical order is checked as the pieces arrive, and the stack set is charged.
impl precision_wire_model::SourceConstruction for ValueStorage {
    type Value = Self;

    fn construct_direct(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
        source: precision_wire_model::SourceNode<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, ValueStorageSourceError> {
        let context = operation.context();
        if precision_wire_model::projection_checkpoint()
            .map_err(ValueStorageSourceError::Projection)?
            .is_break()
        {
            return Ok(std::ops::ControlFlow::Break(()));
        }
        // TODO: Admit child mapping and preserve semantic failures through owned-field cleanup.
        let std::ops::ControlFlow::Continue(mut fields) = operation.with_child(ValueStorageSourceError::Fields, |child|
            <ValueStorageFields<Vec<StoragePiece>> as precision_wire_model::SourceConstruction>::construct_direct(child, source)
        )? else { return Ok(std::ops::ControlFlow::Break(())); };
        // TODO: Admit the deferred order verdict and validation result until their final selection.
        let validation = validate_constructed_pieces(context, &mut fields);
        match validation {
            Err(source) => {
                return operation
                    .fail(source)
                    .map(|_| std::ops::ControlFlow::Break(()));
            }
            Ok(std::ops::ControlFlow::Break(())) => return Ok(std::ops::ControlFlow::Break(())),
            Ok(std::ops::ControlFlow::Continue(())) => {}
        }
        // The pieces retain their original capacity through the construction destination.
        let Some(&head) = fields.pieces.first() else {
            return operation
                .fail(ValueStorageSourceError::ConstructedStorage(
                    StorageError::NoPieces,
                ))
                .map(|_| std::ops::ControlFlow::Break(()));
        };
        for index in 1..fields.pieces.len() {
            if context
                .checkpoint()
                .map_err(ValueStorageSourceError::Projection)?
                .is_break()
            {
                return Ok(std::ops::ControlFlow::Break(()));
            }
            fields.pieces.swap(index - 1, index);
        }
        let _ = fields.pieces.pop();
        Ok(std::ops::ControlFlow::Continue(Self {
            fields: ValueStorageFields {
                size: fields.size,
                pieces: NonEmpty {
                    head,
                    tail: fields.pieces,
                },
            },
        }))
    }
}

/// Validates the constructed pieces: their order, their values, their registers and their stack.
fn validate_constructed_pieces(
    context: &precision_wire_model::SourceContext<'_>,
    fields: &mut ValueStorageFields<Vec<StoragePiece>>,
) -> Result<std::ops::ControlFlow<()>, ValueStorageSourceError> {
    if fields.size.get() == 0 {
        return Err(ValueStorageSourceError::ConstructedStorage(
            StorageError::ZeroValueSize,
        ));
    }
    let replay = CheckedStoragePieces {
        pieces: &fields.pieces,
        context,
    };
    let std::ops::ControlFlow::Continue((_, order_failure)) =
        validate_piece_order(&replay).map_err(constructed_failure)?
    else {
        return Ok(std::ops::ControlFlow::Break(()));
    };
    let std::ops::ControlFlow::Continue(sort_scope) =
        ValidationBuffer::<StoragePiece>::admit_sort(context)?
    else {
        return Ok(std::ops::ControlFlow::Break(()));
    };
    if ValidationBuffer::sort_charged(context, &mut fields.pieces)?.is_break()
        || ValidationBuffer::deduplicate_charged(context, &mut fields.pieces)?.is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    drop(sort_scope);
    if context
        .checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    let replay = CheckedStoragePieces {
        pieces: &fields.pieces,
        context,
    };
    if validate_values(fields.size, &replay)
        .map_err(constructed_failure)?
        .is_break()
        || admit_registers(&replay)
            .map_err(constructed_failure)?
            .is_break()
        || validate_constructed_stack(context, &replay)?.is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    if precision_wire_model::projection_checkpoint()
        .map_err(ValueStorageSourceError::Projection)?
        .is_break()
    {
        return Ok(std::ops::ControlFlow::Break(()));
    }
    if let Some(source) = order_failure {
        return Err(ValueStorageSourceError::ConstructedOrder(source));
    }
    Ok(std::ops::ControlFlow::Continue(()))
}

/// Bytes of the local frame: the `bytes` already counted, beside the state the route keeps.
fn local_storage_bytes(bytes: u64, selected: usize) -> Result<u64, ValueStorageSourceError> {
    use precision_wire_model::{Projection, TypedFailureCapture};
    use std::ops::ControlFlow;

    type Reply<T> = Result<T, ValueStorageSourceError>;

    let local_reply = selected
        .max(size_of::<Reply<Projection>>())
        .max(size_of::<Reply<ControlFlow<(), ControlFlow<(), Projection>>>>());
    precision_wire_model::checked_workspace_size(
        bytes,
        &[
            size_of::<Option<TypedFailureCapture>>(),
            size_of::<(
                &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
                &precision_wire_model::SourceContext<'_>,
                precision_wire_model::SourceNode<'_>,
                &mut precision_wire_model::ModelVisitor<'_>,
            )>(),
            local_reply,
            size_of::<Option<&precision_wire_model::SourceObject<'_>>>(),
        ],
    )
    .map_err(ValueStorageSourceError::Projection)
}

/// Bytes of the setup and of the frame of the staged route.
fn staged_storage_bytes(
    view_setup: u64,
    bytes: u64,
    selected: usize,
) -> Result<(u64, u64), ValueStorageSourceError> {
    use precision_wire_model::{Projection, TypedFailureBoundaryError, TypedFailureCapture};

    let setup_bytes = precision_wire_model::checked_workspace_size(
        view_setup,
        &[
            size_of::<StorageOperationState<'_, '_, '_, '_>>(),
            size_of::<StorageOperationState<'_, '_, '_, '_>>(),
            size_of::<
                fn(
                    &precision_wire_model::TypedFailureCapture,
                    StorageOperationState<'_, '_, '_, '_>,
                )
                    -> Result<precision_wire_model::Projection, ValueStorageSourceError>,
            >(),
        ],
    )
    .map_err(ValueStorageSourceError::Projection)?;
    let bytes = precision_wire_model::checked_workspace_size(
        bytes,
        &[
            size_of::<TypedFailureCapture>(),
            selected.max(size_of::<
                Result<Projection, TypedFailureBoundaryError<ValueStorageSourceError>>,
            >()),
            size_of::<
                Result<
                    precision_wire_model::ScratchGrant<'_>,
                    precision_wire_model::ScratchRefusal,
                >,
            >(),
            size_of::<precision_wire_model::ScratchGrant<'_>>(),
        ],
    )
    .map_err(ValueStorageSourceError::Projection)?;
    Ok((setup_bytes, bytes))
}

/// Constructs a storage value from a source that admits its frames under local checkpoints.
///
/// `view` holds the bytes of the validation view, to set up and to keep.
/// `selected` holds the bytes of the selected field reply.
fn with_local_storage_source(
    operation: &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
    source: precision_wire_model::SourceNode<'_>,
    visitor: &mut precision_wire_model::ModelVisitor<'_>,
    bytes: u64,
    view: (u64, u64),
    selected: usize,
) -> Result<precision_wire_model::Projection, ValueStorageSourceError> {
    use precision_wire_model::Projection;
    use std::ops::ControlFlow;

    let context = operation.context();
    let (view_setup, view_resident) = view;
    let bytes = local_storage_bytes(bytes, selected)?;
    let object = match source {
        precision_wire_model::SourceNode::Object(object) if object.can_replay_member_paths() => {
            Some(object)
        }
        _ => None,
    };
    let (local_bytes, setup_bytes) = if object.is_some() {
        if prove_storage_declaration(operation, source)?.is_break() {
            return Ok(Projection::Stopped);
        }
        (bytes - view_resident, 0)
    } else {
        (bytes, view_setup)
    };
    let projected = operation.with_prepared_local_construction(
        local_bytes,
        setup_bytes,
        |capture, prepared| {
            let checkpoint = context
                .local_source_checkpoint()
                .map_err(ValueStorageSourceError::Projection)?
                .ok_or(ValueStorageSourceError::Projection(
                    precision_wire_model::ProjectionError::MissingScratchCheckpoint,
                ))?;
            if checkpoint.is_break() {
                return Ok(std::ops::ControlFlow::Break(()));
            }
            let failure = StorageFailure::new(None);
            if let Some(object) = object {
                prepared.complete();
                let checkpoint = context
                    .local_source_checkpoint()
                    .map_err(ValueStorageSourceError::Projection)?
                    .ok_or(ValueStorageSourceError::Projection(
                        precision_wire_model::ProjectionError::MissingScratchCheckpoint,
                    ))?;
                if checkpoint.is_break() {
                    return Ok(ControlFlow::Break(()));
                }
                let size = validated_storage_size(operation, source, capture, &failure);
                if let Some(source) = failure.borrow_mut().take() {
                    return Err(source);
                }
                let ControlFlow::Continue(size) = size else {
                    return Ok(ControlFlow::Break(()));
                };
                return deliver_verified_storage(
                    operation, object, size, visitor, capture, &failure,
                )
                .map(ControlFlow::Continue);
            }

            let mut validate = storage_source_validator((operation, source, capture, &failure));
            prepared.complete();
            let checkpoint = context
                .local_source_checkpoint()
                .map_err(ValueStorageSourceError::Projection)?
                .ok_or(ValueStorageSourceError::Projection(
                    precision_wire_model::ProjectionError::MissingScratchCheckpoint,
                ))?;
            if checkpoint.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            project_storage_selected(
                operation,
                source,
                visitor,
                capture,
                &failure,
                Some(&mut validate),
            )
            .map(ControlFlow::Continue)
        },
        ValueStorageSourceError::Projection,
        || {
            ValueStorageSourceError::Projection(
                precision_wire_model::ProjectionError::UnreportedTypedFailure,
            )
        },
    )?;
    Ok(projected.continue_value().unwrap_or(Projection::Stopped))
}

impl precision_wire_model::SourceModel for ValueStorage {
    type Error = ValueStorageSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;

        match source {
            ValueStorageSourceError::Fields(source) => <ValueStorageFields<Vec<StoragePiece>> as precision_wire_model::SourceModel>::classify_source_failure(source),
            ValueStorageSourceError::Order(_) | ValueStorageSourceError::Storage(_)
            | ValueStorageSourceError::ReplayShape(_) | ValueStorageSourceError::MissingReplay { .. } => SourceFailureClass::Unknown,
            ValueStorageSourceError::ConstructedOrder(_) | ValueStorageSourceError::ConstructedStorage(_)
            | ValueStorageSourceError::ValidationOrder(_) | ValueStorageSourceError::ValidationStorage(_) => SourceFailureClass::SemanticRejection,
            ValueStorageSourceError::Scratch(_) | ValueStorageSourceError::Allocation(_)
            | ValueStorageSourceError::Projection(_) => SourceFailureClass::Operational,
            ValueStorageSourceError::Pieces(source) => source.classify(|_| SourceFailureClass::Unknown),
            ValueStorageSourceError::Replay(source) => source.classify(|_| SourceFailureClass::Unknown),
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        use precision_wire_model::SourceModel;

        match source {
            ValueStorageSourceError::Fields(source) => <ValueStorageFields<Vec<StoragePiece>> as SourceModel>::visit_source_failure_diagnostics(source, visitor),
            ValueStorageSourceError::Pieces(source) => source.visit_diagnostics(StoragePiece::visit_source_failure_diagnostics, visitor),
            ValueStorageSourceError::Replay(source) => source.visit_diagnostics(|source, visitor| match source {
                StorageSourceFieldError::Size(source) => BitCount::visit_source_failure_diagnostics(source, visitor),
                StorageSourceFieldError::Pieces(_) => Ok(std::ops::ControlFlow::Continue(())),
            }, visitor),
            ValueStorageSourceError::Order(_) | ValueStorageSourceError::Storage(_)
            | ValueStorageSourceError::ValidationOrder(_) | ValueStorageSourceError::ValidationStorage(_)
            | ValueStorageSourceError::ConstructedOrder(_) | ValueStorageSourceError::ConstructedStorage(_)
            | ValueStorageSourceError::Scratch(_) | ValueStorageSourceError::Allocation(_) | ValueStorageSourceError::Projection(_)
            | ValueStorageSourceError::ReplayShape(_) | ValueStorageSourceError::MissingReplay { .. } => Ok(std::ops::ControlFlow::Continue(())),
        }
    }

    fn with_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::SourceNode<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        use precision_wire_model::Projection;
        use std::ops::ControlFlow;

        type Reply<T> = Result<T, ValueStorageSourceError>;
        type FieldsError =
            <ValueStorageFields<Vec<StoragePiece>> as precision_wire_model::SourceModel>::Error;

        let context = operation.context();
        if precision_wire_model::projection_checkpoint()
            .map_err(ValueStorageSourceError::Projection)?
            .is_break()
        {
            return Ok(precision_wire_model::Projection::Stopped);
        }
        let (view_setup, view_resident) = callback_storage_sizes::<
            StorageValidationState<'_, '_, '_>,
            _,
        >(storage_source_validator)
        .map_err(ValueStorageSourceError::Projection)?;
        // TODO: Complete caller, member-result and release-reentry ownership before qualification.
        let base = const {
            precision_wire_model::checked_workspace_size(
                0,
                &[
                    size_of::<StorageFailure>(),
                    size_of::<Option<ValueStorageSourceError>>(),
                    size_of::<Option<Projection>>(),
                ],
            )
        }
        .map_err(ValueStorageSourceError::Projection)?;
        let bytes = base
            .checked_add(view_resident)
            .ok_or(ValueStorageSourceError::Projection(
                precision_wire_model::ProjectionError::WorkspaceSizeOverflow,
            ))?;
        // Typed field conversion can overlap its selected destination. The
        // final protocol wrappers consume the selected result one at a time.
        let field_reply = size_of::<Result<Projection, FieldsError>>()
            .max(size_of::<Result<ControlFlow<(), Projection>, FieldsError>>());
        let selected = field_reply + size_of::<Reply<ControlFlow<(), Projection>>>();
        if let Some(progress) = context
            .local_source_checkpoint()
            .map_err(ValueStorageSourceError::Projection)?
        {
            if progress.is_break() {
                return Ok(Projection::Stopped);
            }
            let view = (view_setup, view_resident);
            return with_local_storage_source(operation, source, visitor, bytes, view, selected);
        }
        let (setup_bytes, bytes) = staged_storage_bytes(view_setup, bytes, selected)?;
        let frame = context.reserve(1, bytes);
        if precision_wire_model::projection_checkpoint()
            .map_err(ValueStorageSourceError::Projection)?
            .is_break()
        {
            return Ok(precision_wire_model::Projection::Stopped);
        }
        let frame = frame?;
        let setup = context.reserve(1, setup_bytes);
        if precision_wire_model::projection_checkpoint()
            .map_err(ValueStorageSourceError::Projection)?
            .is_break()
        {
            return Ok(precision_wire_model::Projection::Stopped);
        }
        let setup = match setup {
            Ok(setup) => setup,
            Err(source) => {
                return operation
                    .fail(source.into())
                    .map(|_| precision_wire_model::Projection::Stopped);
            }
        };
        let outcome = precision_wire_model::with_typed_failure_state(
            (operation, source, visitor, &frame, setup),
            project_storage_captured,
        )
        .map_err(|source| match source {
            precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
            precision_wire_model::TypedFailureBoundaryError::Unreported => {
                ValueStorageSourceError::Projection(
                    precision_wire_model::ProjectionError::UnreportedTypedFailure,
                )
            }
        });
        let outcome = match outcome {
            Err(source) => operation
                .fail(source)
                .map(|_| precision_wire_model::Projection::Stopped),
            outcome => outcome,
        };
        drop(frame);
        if outcome.is_ok()
            && precision_wire_model::projection_checkpoint()
                .map_err(ValueStorageSourceError::Projection)?
                .is_break()
        {
            return Ok(precision_wire_model::Projection::Stopped);
        }
        outcome
    }
}

impl precision_wire_model::BufferedSourceConstruction for ValueStorage {
    type Value = Self;

    fn construct_buffered(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, ValueStorageSourceError>,
        source: precision_wire_model::BufferedSource<'_>,
    ) -> Result<std::ops::ControlFlow<(), Self>, ValueStorageSourceError> {
        <Self as precision_wire_model::SourceConstruction>::construct_direct(
            operation,
            source.node(),
        )
    }
}

impl precision_wire_model::BufferedSourceModel for ValueStorage {
    type Error = ValueStorageSourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <Self as precision_wire_model::SourceModel>::classify_source_failure(source)
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<std::ops::ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError>
    {
        <Self as precision_wire_model::SourceModel>::visit_source_failure_diagnostics(
            source, visitor,
        )
    }

    fn with_buffered_source(
        operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: precision_wire_model::BufferedSource<'_>,
        visitor: &mut precision_wire_model::ModelVisitor<'_>,
    ) -> Result<precision_wire_model::Projection, Self::Error> {
        let std::ops::ControlFlow::Continue(value) =
            <Self as precision_wire_model::BufferedSourceConstruction>::construct_buffered(
                operation, source,
            )?
        else {
            return Ok(precision_wire_model::Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_wire_model::{
        ModelProjectionError, SourceContext, SourceNode, SourceObjectProvider, SourcePosition,
        SourceProvider, SourceSequenceProvider, SourceVisitor, WireText,
        model_source_factory_bytes, prepare_model_source, project_model_source, source_object_root,
    };
    use std::{cell::Cell, ops::ControlFlow};

    #[derive(Debug)]
    struct EmptyPieces<'a>(&'a std::cell::Cell<bool>);
    impl precision_wire_model::SourceProvider for EmptyPieces<'_> {
        fn visit_source_position(
            &self,
            _: precision_wire_model::SourcePosition,
            _: &mut precision_wire_model::SourceVisitor<'_>,
        ) -> std::ops::ControlFlow<()> {
            panic!("empty pieces have no positions")
        }
    }
    impl precision_wire_model::SourceSequenceProvider for EmptyPieces<'_> {
        fn visit_element_positions(
            &self,
            _: &mut dyn FnMut(precision_wire_model::SourcePosition) -> std::ops::ControlFlow<()>,
        ) -> std::ops::ControlFlow<()> {
            self.0.set(true);
            std::ops::ControlFlow::Continue(())
        }
    }

    #[derive(Debug)]
    struct StorageProvider<'a> {
        size: &'static str,
        pieces_visited: &'a Cell<bool>,
        later_effect: &'a Cell<bool>,
        later_stop_attempted: &'a Cell<bool>,
        capture: &'a precision_wire_model::TypedFailureCapture,
    }
    impl SourceProvider for StorageProvider<'_> {
        fn visit_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            match position.value() {
                0 => visitor(SourceNode::Text(WireText::Utf8(self.size))),
                1 => precision_wire_model::source_sequence_root(
                    &EmptyPieces(self.pieces_visited),
                    visitor,
                ),
                _ => panic!("unknown storage position"),
            }
        }
    }
    impl SourceObjectProvider for StorageProvider<'_> {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            let size_flow = visitor(WireText::Utf8("size"), SourcePosition::new(0));
            if size_flow.is_break() {
                self.later_stop_attempted.set(true);
                assert_eq!(self.capture.capture(), Ok(false));
            }
            size_flow?;
            let flow = visitor(WireText::Utf8("pieces"), SourcePosition::new(1));
            if self.pieces_visited.get() && flow.is_break() {
                self.later_stop_attempted.set(true);
                assert_eq!(self.capture.capture(), Ok(false));
            }
            flow?;
            if self.pieces_visited.get() {
                self.later_effect.set(true);
            }
            ControlFlow::Continue(())
        }
    }

    #[test]
    fn invalid_storage_stops_the_enclosing_member_before_later_effects() {
        let pieces_visited = Cell::new(false);
        let later_effect = Cell::new(false);
        let later_stop_attempted = Cell::new(false);
        let account = precision_fixtures::SourceScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let deliver = |size: &'static str| {
            precision_wire_model::with_typed_failure_scope(|capture| {
                let provider = StorageProvider {
                    size,
                    pieces_visited: &pieces_visited,
                    later_effect: &later_effect,
                    later_stop_attempted: &later_stop_attempted,
                    capture,
                };
                let mut result = None;
                let delivered =
                    precision_wire_model::source_object_root(&provider, &mut |source| {
                        let failure = StorageFailure::new(None);
                        let operation = precision_wire_model::ModelOperation::raw(&context);
                        let projected = validate_source(&operation, source, capture, &failure);
                        result = Some(match failure.into_inner() {
                            Some(source) => Err(source),
                            None => projected,
                        });
                        ControlFlow::Break(())
                    });
                assert!(delivered.is_break());
                result.expect("storage source was delivered")
            })
        };
        let outcome = deliver("8");
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(
                ValueStorageSourceError::ValidationStorage(StorageError::NoPieces)
            ))
        ));
        assert!(pieces_visited.get());
        assert!(!later_effect.get());
        assert!(later_stop_attempted.get());
        assert_eq!(account.retained(), 0);

        pieces_visited.set(false);
        later_effect.set(false);
        later_stop_attempted.set(false);
        let outcome = deliver("0");
        assert!(matches!(
            outcome,
            Err(precision_wire_model::TypedFailureBoundaryError::Operation(
                ValueStorageSourceError::ValidationStorage(StorageError::ZeroValueSize)
            ))
        ));
        assert!(!pieces_visited.get());
        assert!(!later_effect.get());
        assert!(later_stop_attempted.get());
        assert_eq!(account.retained(), 0);

        pieces_visited.set(false);
        later_effect.set(false);
        later_stop_attempted.set(false);
        let outcome = deliver("not-a-number");
        let Err(precision_wire_model::TypedFailureBoundaryError::Operation(
            ValueStorageSourceError::Replay(precision_wire_model::CollectionSourceError::Element {
                index: 0,
                source: StorageSourceFieldError::Size(source),
            }),
        )) = outcome
        else {
            panic!("the indexed original size failure must survive")
        };
        let parse = std::error::Error::source(&source)
            .unwrap()
            .downcast_ref::<std::num::ParseIntError>()
            .unwrap();
        assert_eq!(parse.kind(), &std::num::IntErrorKind::InvalidDigit);
        assert!(!pieces_visited.get());
        assert!(!later_effect.get());
        assert!(later_stop_attempted.get());
        assert_eq!(account.retained(), 0);
    }
    use crate::{RegisterSlice, StackLocation, StorageLocation};
    use precision_binary_model::{ByteDisplacement, X86Register, X86Register32};

    #[derive(Debug)]
    struct NoPieces;
    impl SourceProvider for NoPieces {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("empty pieces have no positions")
        }
    }
    impl SourceSequenceProvider for NoPieces {
        fn visit_element_positions(
            &self,
            _: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }
    #[derive(Debug)]
    struct ChangingStorage<'a>(&'a Cell<usize>);
    impl SourceProvider for ChangingStorage<'_> {
        fn visit_source_position(
            &self,
            position: SourcePosition,
            visitor: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            match position.value() {
                41 => precision_wire_model::source_sequence_root(&NoPieces, visitor),
                73 => {
                    let reads = self.0.get();
                    self.0.set(reads + 1);
                    visitor(SourceNode::Text(WireText::Utf8(if reads == 0 {
                        "8"
                    } else {
                        "invalid"
                    })))
                }
                _ => panic!("unknown storage position"),
            }
        }
    }
    impl SourceObjectProvider for ChangingStorage<'_> {
        fn visit_member_positions(
            &self,
            visitor: &mut dyn FnMut(WireText<'_>, SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            visitor(WireText::Utf8("pieces"), SourcePosition::new(41))?;
            visitor(WireText::Utf8("size"), SourcePosition::new(73))
        }
    }

    #[test]
    fn replayed_size_error_keeps_the_collection_ordinal() {
        let reads = Cell::new(0);
        let account = precision_fixtures::SourceScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(32, 1).unwrap();
        let mut result = None;
        let mut effects = 0;
        let delivered = source_object_root(&ChangingStorage(&reads), &mut |node| {
            let ControlFlow::Continue(bytes) =
                model_source_factory_bytes::<ValueStorage>().unwrap()
            else {
                panic!("factory stopped")
            };
            let factory = context.reserve(1, bytes).unwrap();
            let ControlFlow::Continue(bootstrap) =
                prepare_model_source::<ValueStorage>(&context).unwrap()
            else {
                panic!("bootstrap stopped")
            };
            drop(factory);
            result = Some(project_model_source::<ValueStorage>(
                bootstrap,
                node,
                &mut |_| {
                    effects += 1;
                    ControlFlow::Continue(())
                },
            ));
            ControlFlow::Continue(())
        });
        assert_eq!(delivered, ControlFlow::Continue(()));
        assert!(
            reads.get() >= 2,
            "the invalid size must be reached during replay"
        );
        assert_eq!(effects, 0);
        let Some(Err(ModelProjectionError::Domain {
            source:
                ValueStorageSourceError::Replay(precision_wire_model::CollectionSourceError::Element {
                    index: 1,
                    source: StorageSourceFieldError::Size(source),
                }),
        })) = &result
        else {
            panic!("the size error must retain ordinal one, not provider position 73: {result:?}");
        };
        let parse = std::error::Error::source(source)
            .and_then(|cause| cause.downcast_ref::<std::num::ParseIntError>())
            .expect("the original integer parse failure must remain available");
        assert_eq!(parse.kind(), &std::num::IntErrorKind::InvalidDigit);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }

    #[test]
    fn value_storage_inspection_preserves_order_and_protocol_causes() {
        use precision_wire_model::{
            CanonicalSequenceError, ProjectionError, SourceFailureClass, SourceModel,
        };

        let order =
            ValueStorageSourceError::Order(CanonicalSequenceError::NotCanonical { position: 2 });
        let protocol = ValueStorageSourceError::Projection(ProjectionError::ZeroRoot);
        assert_eq!(
            ValueStorage::classify_source_failure(&order),
            SourceFailureClass::Unknown
        );
        assert_eq!(
            ValueStorage::classify_source_failure(&protocol),
            SourceFailureClass::Operational
        );
    }

    #[test]
    fn constructed_and_replayed_order_failures_remain_distinct() {
        use precision_wire_model::{SourceFailureClass, SourceModel};

        let pieces = [register(8, 8, 8), register(0, 0, 8)];
        let order_failure = || {
            let std::ops::ControlFlow::Continue((_, Some(source))) =
                validate_piece_order(&pieces[..]).unwrap()
            else {
                panic!("the reversed pieces must retain their order failure");
            };
            ValueStorageSourceError::Order(source)
        };
        let constructed = constructed_failure(order_failure());
        let validated = validation_failure(order_failure());
        let replayed = order_failure();
        assert!(matches!(
            &constructed,
            ValueStorageSourceError::ConstructedOrder(_)
        ));
        assert!(matches!(
            &validated,
            ValueStorageSourceError::ValidationOrder(_)
        ));
        assert!(matches!(&replayed, ValueStorageSourceError::Order(_)));
        assert_eq!(
            ValueStorage::classify_source_failure(&constructed),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            ValueStorage::classify_source_failure(&validated),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            ValueStorage::classify_source_failure(&replayed),
            SourceFailureClass::Unknown
        );
        let constructed = constructed_failure(StorageError::ZeroValueSize.into());
        let validated = validation_failure(StorageError::ZeroValueSize.into());
        let replayed = ValueStorageSourceError::Storage(StorageError::ZeroValueSize);
        assert!(matches!(
            &validated,
            ValueStorageSourceError::ValidationStorage(StorageError::ZeroValueSize)
        ));
        assert_eq!(
            ValueStorage::classify_source_failure(&constructed),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            ValueStorage::classify_source_failure(&validated),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            ValueStorage::classify_source_failure(&replayed),
            SourceFailureClass::Unknown
        );
    }

    #[test]
    fn earlier_typed_stop_precedes_storage_validation_and_visitor() {
        use precision_wire_model::{Projection, SourceContext, SourceModel, SourceNode};

        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let context = SourceContext::refusing();
            let operation = precision_wire_model::ModelOperation::raw(&context);
            let projected = ValueStorage::with_source(&operation, SourceNode::Null, &mut |_| {
                panic!("stopped storage reached its visitor")
            });
            assert!(matches!(projected, Ok(Projection::Stopped)));
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }

    #[test]
    fn interrupted_piece_replay_does_not_finalize_order_or_occupancy() {
        struct StoppedPieces(std::cell::Cell<usize>);

        impl StoragePieceTraversal for StoppedPieces {
            type Error = StorageError;

            fn checkpoint(&self) -> Result<std::ops::ControlFlow<()>, Self::Error> {
                Ok(std::ops::ControlFlow::Continue(()))
            }

            fn visit(
                &self,
                visitor: &mut dyn FnMut(
                    StoragePiece,
                )
                    -> Result<std::ops::ControlFlow<()>, Self::Error>,
            ) -> Result<precision_wire_model::Projection, Self::Error> {
                for piece in [register(8, 8, 8), register(0, 0, 8)] {
                    self.0.set(self.0.get() + 1);
                    if visitor(piece)?.is_break() {
                        return Ok(precision_wire_model::Projection::Stopped);
                    }
                }
                Ok(precision_wire_model::Projection::Stopped)
            }
        }

        let pieces = StoppedPieces(std::cell::Cell::new(0));
        assert!(matches!(
            validate_piece_order(&pieces).unwrap(),
            std::ops::ControlFlow::Break(())
        ));
        assert_eq!(pieces.0.replace(0), 2);
        assert_eq!(
            validate_values(BitCount::new(32), &pieces).unwrap(),
            std::ops::ControlFlow::Break(())
        );
        assert_eq!(pieces.0.replace(0), 2);
        assert_eq!(
            admit_registers(&pieces).unwrap(),
            std::ops::ControlFlow::Break(())
        );
        assert_eq!(pieces.0.get(), 2);
    }

    #[test]
    fn member_replay_preserves_the_actual_wrong_root_shape_before_visitor_effects() {
        let account = precision_fixtures::SourceScratchAccount::new(u64::MAX);
        let context = precision_wire_model::SourceContext::charged(&account);
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            visit_storage_member(
                &context,
                precision_wire_model::SourceNode::Boolean(false),
                SIZE_MEMBER,
                SIZE_POSITION,
                capture,
                &mut |_, _, _| panic!("an invalid root reached the member visitor"),
            )
        });
        let Err(precision_wire_model::TypedFailureBoundaryError::Operation(refusal)) = outcome
        else {
            panic!("the original shape refusal must be returned")
        };
        match refusal {
            ValueStorageSourceError::ReplayShape(source) => assert_eq!(
                source,
                precision_wire_model::SourceShapeError::MismatchChoices {
                    expected: &[
                        precision_wire_model::SourceShape::Object,
                        precision_wire_model::SourceShape::Sequence,
                    ],
                    found: precision_wire_model::SourceShape::Boolean,
                }
            ),
            other => panic!("the exact replay shape cause is required, got {other:?}"),
        }
        assert_eq!(account.retained(), 0);
    }
    fn register(value_offset: u64, offset: u64, size: u64) -> StoragePiece {
        StoragePiece::builder()
            .value_offset(BitCount::new(value_offset))
            .location(StorageLocation::Register {
                slice: RegisterSlice::builder()
                    .register(X86Register::General {
                        register: X86Register32::Eax,
                    })
                    .offset(BitCount::new(offset))
                    .size(BitCount::new(size))
                    .build()
                    .unwrap(),
            })
            .build()
    }
    fn stack(value_offset: u64, offset: i64, size: u64) -> StoragePiece {
        StoragePiece::builder()
            .value_offset(BitCount::new(value_offset))
            .location(StorageLocation::Stack {
                location: StackLocation::builder()
                    .offset(ByteDisplacement::new(offset))
                    .size(BitCount::new(size))
                    .build()
                    .unwrap(),
            })
            .build()
    }
    fn storage(size: u64, pieces: Vec<StoragePiece>) -> Result<ValueStorage, StorageError> {
        ValueStorage::builder()
            .size(BitCount::new(size))
            .pieces(pieces)
            .build()
    }

    #[test]
    fn checked_storage_comparison_preserves_order_and_every_stop() {
        let cases = [
            storage(64, vec![register(0, 0, 16), stack(32, 8, 16)]).unwrap(),
            storage(64, vec![register(0, 0, 16), stack(32, 16, 16)]).unwrap(),
            storage(64, vec![register(0, 0, 16)]).unwrap(),
            storage(128, vec![register(0, 0, 16)]).unwrap(),
            storage(
                1024,
                (0..64_u32)
                    .map(|index| stack(u64::from(index) * 16, i64::from(index) * 2, 8))
                    .collect(),
            )
            .unwrap(),
        ];
        for left in &cases {
            for right in &cases {
                let mut calls = 0;
                let actual = left
                    .compare_checked(right, &mut || {
                        calls += 1;
                        Ok::<_, usize>(())
                    })
                    .unwrap();
                assert_eq!(actual, left.cmp(right));
                for stop in 1..=calls {
                    let mut reached = 0;
                    assert_eq!(
                        left.compare_checked(right, &mut || {
                            reached += 1;
                            if reached == stop { Err(stop) } else { Ok(()) }
                        }),
                        Err(stop)
                    );
                }
                let mut conflict_checks = 0;
                let conflict = left
                    .conflicts_with_checked(right, &mut || {
                        conflict_checks += 1;
                        Ok::<_, usize>(())
                    })
                    .unwrap();
                assert_eq!(conflict, left.conflicts_with(right));
                for stop in 1..=conflict_checks {
                    let mut reached = 0;
                    assert_eq!(
                        left.conflicts_with_checked(right, &mut || {
                            reached += 1;
                            if reached == stop { Err(stop) } else { Ok(()) }
                        }),
                        Err(stop)
                    );
                }
            }
        }
    }

    #[test]
    fn checked_storage_copy_retains_backing_and_releases_on_every_stop() {
        use std::cell::Cell;
        #[derive(Debug, thiserror::Error)]
        #[error("storage checkpoint stopped")]
        struct Stop;
        #[derive(Debug)]
        struct Grant<'a> {
            live: &'a Cell<usize>,
            bytes: usize,
        }
        impl Drop for Grant<'_> {
            fn drop(&mut self) {
                self.live.set(self.live.get() - self.bytes);
            }
        }
        let source = storage(
            1024,
            (0..64_u32)
                .map(|index| stack(u64::from(index) * 16, i64::from(index) * 2, 8))
                .collect(),
        )
        .unwrap();
        let live = Cell::new(0);
        let sibling = Grant {
            live: &live,
            bytes: size_of::<u64>(),
        };
        live.set(sibling.bytes);
        let mut admit = |count: usize, width: usize| {
            let bytes = count.checked_mul(width).unwrap();
            live.set(live.get() + bytes);
            Ok::<_, Stop>(Grant { live: &live, bytes })
        };
        let single = storage(32, vec![register(0, 0, 32)]).unwrap();
        let single_copy = single
            .copy_checked(&mut admit, &mut || Ok::<_, Stop>(()))
            .unwrap();
        assert_eq!(single_copy.value(), &single);
        assert_eq!(
            live.get(),
            sibling.bytes + size_of::<super::super::ScopedValueStorage<Grant<'_>>>()
        );
        drop(single_copy);
        let mut checks = 0;
        let copy = source
            .copy_checked(&mut admit, &mut || {
                checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap();
        assert_eq!(copy.value(), &source);
        assert!(live.get() > sibling.bytes);
        drop(copy);
        assert_eq!(live.get(), sibling.bytes);
        for stop in 1..=checks {
            let mut reached = 0;
            let result = source.copy_checked(&mut admit, &mut || {
                reached += 1;
                if reached == stop { Err(Stop) } else { Ok(()) }
            });
            assert!(matches!(
                result,
                Err(super::super::CheckedStorageError::Stopped(Stop))
            ));
            assert_eq!(live.get(), sibling.bytes);
        }
        let whole = storage(64, vec![register(0, 0, 32), stack(32, 8, 32)]).unwrap();
        let partial = storage(64, vec![register(0, 0, 16)]).unwrap();
        let mut common_checks = 0;
        let common = whole
            .common_known_checked(&partial, &mut admit, &mut || {
                common_checks += 1;
                Ok::<_, Stop>(())
            })
            .unwrap()
            .unwrap();
        assert_eq!(common.value(), &partial);
        drop(common);
        assert_eq!(live.get(), sibling.bytes);
        for stop in 1..=common_checks {
            let mut reached = 0;
            let result = whole.common_known_checked(&partial, &mut admit, &mut || {
                reached += 1;
                if reached == stop { Err(Stop) } else { Ok(()) }
            });
            assert!(matches!(
                result,
                Err(super::super::CheckedStorageError::Stopped(Stop))
            ));
            assert_eq!(live.get(), sibling.bytes);
        }
        drop(sibling);
        assert_eq!(live.get(), 0);
    }
    #[test]
    fn source_stack_capacity_is_charged_at_its_own_complete_growth_boundary() {
        use precision_wire_model::{ScratchRefusal, SourceContext};

        let pieces = [
            stack(0, 0, 32),
            stack(32, 8, 32),
            stack(64, 16, 32),
            stack(96, 24, 32),
            stack(128, 32, 32),
        ];
        let entry_bytes = size_of::<StackEntry>() as u64;
        let comparison = ValidationBuffer::<StackEntry>::sort_workspace_bytes().unwrap();
        for (count, capacity, growth_peak) in [(4, 4, 4), (5, 8, 12)] {
            let peak = 32 + (growth_peak * entry_bytes).max(capacity * entry_bytes + comparison);
            for limit in [peak - 1, peak] {
                let account = precision_fixtures::SourceScratchAccount::new(limit);
                let context = SourceContext::charged(&account);
                let sibling = context.reserve(32, 1).unwrap();
                let outcome = validate_source_stack(&context, &pieces[..count], Err);
                if limit == peak {
                    assert!(
                        matches!(outcome, Ok(std::ops::ControlFlow::Continue(()))),
                        "{outcome:?}"
                    );
                    assert_eq!(account.refusal(), None);
                } else {
                    assert!(matches!(
                        outcome,
                        Err(ValueStorageSourceError::Scratch(ScratchRefusal))
                    ));
                    let (retained, requested) =
                        if capacity * entry_bytes + comparison > growth_peak * entry_bytes {
                            (32 + capacity * entry_bytes, comparison)
                        } else if count == 4 {
                            (32, 4 * entry_bytes)
                        } else {
                            (32 + 4 * entry_bytes, 8 * entry_bytes)
                        };
                    assert_eq!(account.refusal(), Some((retained, requested)));
                }
                assert_eq!(account.retained(), 32);
                drop(sibling);
                assert_eq!(account.retained(), 0);
            }
        }
        assert!(matches!(
            validate_source_stack(&SourceContext::refusing(), &[register(0, 0, 32)][..], Err),
            Ok(std::ops::ControlFlow::Continue(()))
        ));
    }
    #[test]
    fn canonicalization_merges_contiguous_pieces_and_preserves_gaps() {
        let whole = storage(32, vec![register(0, 0, 32)]).unwrap();
        let split = storage(
            32,
            vec![register(16, 16, 16), register(0, 0, 16), register(0, 0, 16)],
        )
        .unwrap();
        assert_eq!(whole, split);
        assert!(whole.is_complete());
        assert_eq!(whole.pieces().len(), 1);
        assert_eq!(whole.size(), BitCount::new(32));
        let partial = storage(64, vec![register(32, 0, 32)]).unwrap();
        assert!(!partial.is_complete());
        assert_eq!(
            partial.pieces().next().unwrap().value_offset(),
            BitCount::new(32)
        );
        assert_eq!(
            storage(64, vec![stack(0, -4, 32), stack(32, 0, 32)]).unwrap(),
            storage(64, vec![stack(0, -4, 64)]).unwrap()
        );
    }
    #[test]
    fn invalid_value_coordinates_and_physical_overlaps_have_distinct_errors() {
        assert_eq!(storage(0, vec![]), Err(StorageError::ZeroValueSize));
        assert_eq!(storage(1, vec![]), Err(StorageError::NoPieces));
        assert!(matches!(
            storage(31, vec![register(0, 0, 32)]),
            Err(StorageError::OutsideValue { .. })
        ));
        assert!(matches!(
            storage(u64::MAX, vec![register(u64::MAX, 0, 1)]),
            Err(StorageError::ValueRangeOverflow { .. })
        ));
        assert!(matches!(
            storage(64, vec![register(0, 0, 32), stack(16, 4, 32)]),
            Err(StorageError::OverlappingValuePieces { .. })
        ));
        assert!(matches!(
            storage(64, vec![register(0, 0, 32), register(32, 0, 32)]),
            Err(StorageError::OverlappingLocations { .. })
        ));
        assert!(matches!(
            storage(64, vec![stack(0, -4, 32), stack(32, -2, 32)]),
            Err(StorageError::OverlappingLocations { .. })
        ));
    }
    #[test]
    fn serde_revalidates_and_canonicalizes_without_losing_partial_storage() {
        let partial = storage(64, vec![stack(32, 4, 32)]).unwrap();
        let json = serde_json::to_string(&partial).unwrap();
        assert_eq!(
            serde_json::from_str::<ValueStorage>(&json).unwrap(),
            partial
        );
        assert!(serde_json::from_str::<ValueStorage>(&json.replace("\"64\"", "\"16\"")).is_err());
        assert!(serde_json::from_str::<ValueStorage>(r#"{"size":"64","pieces":[]}"#).is_err());
        assert!(
            serde_json::from_str::<ValueStorage>(r#"{"size":"64","pieces":[],"extra":0}"#).is_err()
        );
        let all = storage(u64::MAX, vec![stack(0, i64::MAX, u64::MAX)]).unwrap();
        assert!(all.is_complete());
        assert_eq!(
            serde_json::from_str::<ValueStorage>(&serde_json::to_string(&all).unwrap()).unwrap(),
            all
        );
    }
    #[test]
    fn common_storage_keeps_only_identical_bit_mappings_and_value_widths() {
        let whole = storage(64, vec![register(0, 0, 32), stack(32, 4, 32)]).unwrap();
        let partial = storage(64, vec![register(8, 8, 16), stack(40, 5, 16)]).unwrap();
        assert_eq!(whole.common_known(&partial), Some(partial.clone()));
        assert_eq!(partial.common_known(&whole), Some(partial.clone()));
        assert_eq!(partial.common_known(&partial), Some(partial));
        let other = storage(64, vec![register(0, 0, 32), stack(32, 8, 32)]).unwrap();
        assert_eq!(
            whole.common_known(&other),
            Some(storage(64, vec![register(0, 0, 32)]).unwrap())
        );
        assert!(
            whole
                .common_known(&storage(32, vec![register(0, 0, 32)]).unwrap())
                .is_none()
        );
        assert!(
            whole
                .common_known(&storage(64, vec![stack(0, 20, 64)]).unwrap())
                .is_none()
        );
    }
    #[test]
    fn unavailable_bits_do_not_contradict_proven_storage() {
        let whole = storage(64, vec![register(0, 0, 32), stack(32, 4, 32)]).unwrap();
        let partial = storage(64, vec![register(8, 8, 16)]).unwrap();
        assert!(!whole.conflicts_with(&partial));
        assert!(!partial.conflicts_with(&whole));
        assert!(!partial.conflicts_with(&storage(64, vec![stack(32, 20, 32)]).unwrap()));
        assert!(whole.conflicts_with(&storage(64, vec![stack(0, 20, 32)]).unwrap()));
        assert!(whole.conflicts_with(&storage(32, vec![register(0, 0, 32)]).unwrap()));
    }
}
