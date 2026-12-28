use crate::codec::stored_root::StoredMemberContext;

use std::{
    convert::Infallible,
    error::Error,
    num::{NonZeroU16, NonZeroUsize},
    ops::{ControlFlow, Range},
};

use justjson::parser::Token;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{
    ProjectionError, SourceModel, SourcePosition, checked_workspace_size, projection_checkpoint,
};

use super::{CanonicalStoredMembers, CanonicalStoredRoot, SourceDocument};
use crate::codec::source::SourceFlow;
use crate::codec::source::{checked_name_index, visit_source_reporting};
use crate::codec::{CheckedSourceEvent, SourceError, SourceEvent, SourceKind, SourceMode};

mod sealed {
    pub trait Sealed {}
}

/// Representation of the complete byte ranges selected from a proved object.
#[doc(hidden)]
pub trait StoredValueSpan: sealed::Sealed + Copy {
    const MAX_EXTENT: usize;

    fn from_bounds(start: usize, end: usize) -> Option<Self>;
    fn bounds(self) -> (usize, usize);
}

/// The span representation for a document of arbitrary length.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct Span {
    start: usize,
    end: NonZeroUsize,
}

impl sealed::Sealed for Span {}

impl StoredValueSpan for Span {
    const MAX_EXTENT: usize = usize::MAX;

    fn from_bounds(start: usize, end: usize) -> Option<Self> {
        debug_assert!(start < end, "a JSON value has a nonempty span");
        Some(Self {
            start,
            end: NonZeroUsize::new(end)?,
        })
    }

    fn bounds(self) -> (usize, usize) {
        (self.start, self.end.get())
    }
}

impl Span {
    fn range(self) -> std::ops::Range<usize> {
        self.start..self.end.get()
    }
}

/// A span in a document whose entire extent fits in sixteen bits.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct CompactStoredSpan {
    start: u16,
    end: NonZeroU16,
}

impl sealed::Sealed for CompactStoredSpan {}

impl StoredValueSpan for CompactStoredSpan {
    const MAX_EXTENT: usize = u16::MAX as usize;

    fn from_bounds(start: usize, end: usize) -> Option<Self> {
        debug_assert!(start < end, "a JSON value has a nonempty span");
        Some(Self {
            start: u16::try_from(start).ok()?,
            end: NonZeroU16::new(u16::try_from(end).ok()?)?,
        })
    }

    fn bounds(self) -> (usize, usize) {
        (usize::from(self.start), usize::from(self.end.get()))
    }
}

/// A compact object borrowed from the original verified terminal.
#[doc(hidden)]
pub struct CompactStoredObject<'source, Root, const N: usize> {
    bytes: &'source [u8],
    model: std::marker::PhantomData<fn() -> Root>,
}

impl<'source, Root: super::StoredObjectModel<N>, const N: usize>
    CompactStoredObject<'source, Root, N>
{
    /// The selection phase's peak before a member span is returned.
    pub const MEMBER_WORKSPACE: usize =
        super::member_literal::compact_object_member_workspace::<Root, N>();

    /// The selection phase's peak while locating two members together.
    pub const PAIR_WORKSPACE: usize =
        super::member_literal::compact_object_pair_workspace::<Root, N>();

    /// Locates both selected members while transferring ownership of this view.
    #[doc(hidden)]
    #[must_use]
    pub fn select_pair(self, ordinals: [u8; 2]) -> (Self, [Option<CompactStoredSpan>; 2]) {
        let Self { bytes, model } = self;
        let (bytes, selected) =
            super::member_literal::compact_object_pair::<Root, N>(bytes, ordinals);
        (Self { bytes, model }, selected)
    }

    /// Locates a supplied model ordinal in the original compact spelling.
    #[must_use]
    pub fn member_span(&self, ordinal: u8) -> Option<CompactStoredSpan> {
        super::member_literal::compact_object_member_span::<Root, N>(self.bytes, ordinal)
    }

    /// Borrows an already selected span from this object's bytes.
    #[must_use]
    pub fn member_bytes(&self, span: CompactStoredSpan) -> Option<&'source [u8]> {
        let (start, end) = span.bounds();
        self.bytes.get(start..end)
    }
}

impl<Root, const N: usize> std::fmt::Debug for CompactStoredObject<'_, Root, N> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CompactStoredObject")
            .field("extent", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MemberOrder {
    Complete,
    WithOmissions,
    Different,
}

/// A complete canonical subvalue whose boundaries were established in a verified document.
#[derive(Debug)]
pub struct CanonicalStoredValue<
    'row,
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static = Infallible,
> {
    document: &'row SourceDocument<'source, 'workspace, 'resources, A, C>,
    span: Span,
}

impl<'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized, C: Error + 'static>
    CanonicalStoredValue<'_, 'source, 'workspace, 'resources, A, C>
{
    /// Exact canonical representation shared by scoped Record and Identity emission.
    #[must_use]
    pub fn bytes(&self) -> &'source [u8] {
        #[expect(
            clippy::indexing_slicing,
            reason = "the span was selected in this document"
        )]
        let bytes = &self.document.bytes[self.span.range()];
        bytes
    }

    /// Selects complete members of a proved object, with absent names in empty slots.
    ///
    /// A non-object returns no table. A checkpoint stop returns a break.
    ///
    /// # Errors
    /// The original traversal or admission refusal.
    pub fn members<const N: usize>(
        &self,
        names: &[&str; N],
    ) -> Selection<'_, 'source, 'workspace, 'resources, A, N, C> {
        select(self.document, self.span.start, names)
    }

    /// Selects members using the same span representation as their containing object.
    ///
    /// # Errors
    /// The original traversal or admission refusal.
    #[doc(hidden)]
    pub fn members_with_spans<const N: usize, S: StoredValueSpan>(
        &self,
        names: &[&str; N],
    ) -> Selection<'_, 'source, 'workspace, 'resources, A, N, C, S> {
        select(self.document, self.span.start, names)
    }

    /// Workspace for the literal request input and its borrowed source.
    #[doc(hidden)]
    pub const REQUEST_INPUT_LITERAL_BYTES: usize = size_of::<(
        &[u8],
        Option<&[u8]>,
        &str,
        &Self,
        &MemoryReservation<'_, '_, A>,
    )>();

    /// Borrows the input digest using the caller's admitted request phase.
    /// Requests with extra entry points or active source checks require the member scan.
    #[doc(hidden)]
    pub fn request_input_literal(
        &self,
        phase: &MemoryReservation<'_, 'resources, A>,
    ) -> Option<&'source [u8]> {
        if !std::ptr::eq(phase.workspace(), self.document.memory)
            || phase.retained_bytes() < Self::REQUEST_INPUT_LITERAL_BYTES as u64
            || self.document.checkpoint.is_some()
            || !self
                .document
                .memory
                .admission()
                .local_source_checkpoint_is_inert()
        {
            return None;
        }
        declared_request_input(self.bytes())
    }
}

fn declared_request_input(request: &[u8]) -> Option<&[u8]> {
    use super::StoredObjectModel;
    use super::member_literal::{declared_member_value, sha256_literal};
    use precision_claims::AnalysisRequest;

    let remaining = request.strip_prefix(AnalysisRequest::MEMBER_LITERAL_PREFIX)?;
    let value = declared_member_value(remaining, "input", true)?;
    let digest = sha256_literal(value)?;
    (value.get(digest.len()) == Some(&b',')).then_some(digest)
}

/// Fixed member spans charged to the source account for the lifetime of the selection.
#[derive(Debug)]
pub struct CanonicalStoredValues<
    'row,
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    const N: usize,
    C: Error + 'static = Infallible,
    S: StoredValueSpan = Span,
> {
    document: &'row SourceDocument<'source, 'workspace, 'resources, A, C>,
    spans: [Option<S>; N],
    object: S,
    _reservation: MemoryReservation<'workspace, 'resources, A>,
}

impl<
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    const N: usize,
    C: Error + 'static,
    S: StoredValueSpan,
> CanonicalStoredValues<'_, 'source, 'workspace, 'resources, A, N, C, S>
{
    /// Exact range of the enclosing object in the original document.
    #[must_use]
    pub fn object_range(&self) -> std::ops::Range<usize> {
        let (start, end) = self.object.bounds();
        start..end
    }

    /// Exact canonical member at the corresponding selection index.
    #[must_use]
    pub fn get(
        &self,
        index: usize,
    ) -> Option<CanonicalStoredValue<'_, 'source, 'workspace, 'resources, A, C>> {
        let (start, end) = self.spans.get(index).copied().flatten()?.bounds();
        let span = Span::from_bounds(start, end)?;
        Some(CanonicalStoredValue {
            document: self.document,
            span,
        })
    }
}

type Selection<'row, 'source, 'workspace, 'resources, A, const N: usize, C = Infallible, S = Span> =
    Result<
        ControlFlow<
            (),
            Option<CanonicalStoredValues<'row, 'source, 'workspace, 'resources, A, N, C, S>>,
        >,
        SourceError<<A as ResourceAdmission>::Error, Infallible, C>,
    >;

/// A single original member position of an already verified row.
#[doc(hidden)]
#[derive(Debug)]
pub struct CanonicalStoredMember<
    'row,
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
> {
    document: &'row SourceDocument<'source, 'workspace, 'resources, A>,
    position: SourcePosition,
}

impl<'row, 'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized>
    CanonicalStoredMember<'row, 'source, 'workspace, 'resources, A>
{
    /// Original account of the verified member.
    #[must_use]
    pub const fn memory(
        &self,
    ) -> &'workspace precision_resource_bounds::ScopedMemory<'resources, A> {
        self.document.memory
    }

    /// Whether the whole original document permits compact value spans.
    #[must_use]
    pub fn supports_compact_value_spans(&self) -> bool {
        self.document.bytes.len() <= CompactStoredSpan::MAX_EXTENT
    }

    /// Consumes the locator to select complete fields from the original member.
    ///
    /// # Errors
    /// Original source, checkpoint or admission refusal.
    pub fn members_with_spans<const N: usize, S: StoredValueSpan>(
        self,
        names: &[&str; N],
    ) -> Selection<'row, 'source, 'workspace, 'resources, A, N, Infallible, S> {
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        select(self.document, self.position.value(), names)
    }
}

/// Selected coordinates from a verified member view, tied to its original bytes.
#[doc(hidden)]
pub struct StoredMemberLocations<
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    const N: usize,
    const M: usize,
> {
    source: &'source [u8],
    indices: &'static [usize; M],
    account: &'workspace precision_resource_bounds::ScopedMemory<'resources, A>,
    positions: super::positions::StoredPositions<M>,
    depth: usize,
}

/// Coordinates carried by the inspected member result from one verified row.
#[doc(hidden)]
pub struct StoredTerminalLocations<
    'source,
    'workspace,
    'resources,
    A,
    Root,
    const N: usize,
    const M: usize,
> where
    A: ResourceAdmission + ?Sized,
    Root: super::StoredObjectModel<N>,
{
    source: &'source [u8],
    account: &'workspace precision_resource_bounds::ScopedMemory<'resources, A>,
    coordinates: TerminalCoordinates<N, M>,
    root: std::marker::PhantomData<fn() -> Root>,
}

impl<A, Root, const N: usize, const M: usize> std::fmt::Debug
    for StoredTerminalLocations<'_, '_, '_, A, Root, N, M>
where
    A: ResourceAdmission + ?Sized,
    Root: super::StoredObjectModel<N>,
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredTerminalLocations")
            .field("coordinates", &self.coordinates)
            .finish_non_exhaustive()
    }
}

impl<A, Root, const N: usize, const M: usize> super::positions::PositionSlots<N>
    for StoredTerminalLocations<'_, '_, '_, A, Root, N, M>
where
    A: ResourceAdmission + ?Sized,
    Root: super::StoredObjectModel<N>,
{
    fn get(&self, index: usize) -> Option<SourcePosition> {
        self.position(index)
    }
}

#[derive(Debug)]
enum TerminalCoordinates<const N: usize, const M: usize> {
    Replay {
        slots: [u8; M],
        positions: super::positions::StoredPositions<M>,
    },
    Observed {
        slots: [u8; M],
        positions: super::positions::CompactStoredPositions<M>,
        terminal: u8,
        fields: super::positions::ObservedTerminalFields<N>,
    },
}

impl<A, Root, const N: usize, const M: usize> StoredTerminalLocations<'_, '_, '_, A, Root, N, M>
where
    A: ResourceAdmission + ?Sized,
    Root: super::StoredObjectModel<N>,
{
    /// Whether the original canonical terminal proof transferred its coordinates.
    #[doc(hidden)]
    #[must_use]
    pub const fn has_terminal(&self) -> bool {
        matches!(&self.coordinates, TerminalCoordinates::Observed { .. })
    }

    fn belongs_to(&self, document: &SourceDocument<'_, '_, '_, A>) -> bool {
        document.checkpoint.is_none()
            && std::ptr::eq(self.source, document.bytes)
            && std::ptr::eq(self.account, document.memory)
    }

    fn position(&self, index: usize) -> Option<SourcePosition> {
        let index = u8::try_from(index).ok()?;
        let selected = |slots: &[u8; M]| slots.iter().position(|slot| *slot == index);
        match &self.coordinates {
            TerminalCoordinates::Replay { slots, positions } => positions.get(selected(slots)?),
            TerminalCoordinates::Observed {
                slots, positions, ..
            } => positions.get(selected(slots)?),
        }
    }
}

/// Borrowed member spans witnessed by the original terminal Record proof.
#[doc(hidden)]
#[derive(Debug)]
pub struct CanonicalStoredTail<'row, 'source, 'workspace, 'resources, A, Root, const N: usize>
where
    A: ResourceAdmission + ?Sized,
    Root: super::StoredObjectModel<N>,
{
    document: &'row SourceDocument<'source, 'workspace, 'resources, A>,
    observed: &'row super::positions::ObservedTerminalFields<N>,
    start: u16,
    model: std::marker::PhantomData<fn() -> Root>,
}

impl<'row, 'source, 'workspace, 'resources, A, Root, const N: usize>
    CanonicalStoredTail<'row, 'source, 'workspace, 'resources, A, Root, N>
where
    A: ResourceAdmission + ?Sized,
    Root: super::StoredObjectModel<N>,
{
    /// Complete original object in the canonical production row.
    #[must_use]
    pub fn object_range(&self) -> std::ops::Range<usize> {
        usize::from(self.start)..self.document.bytes.len() - 1
    }

    /// Reads one complete original value using its declared member name.
    #[must_use]
    pub fn get(
        &self,
        name: &str,
    ) -> Option<CanonicalStoredValue<'row, 'source, 'workspace, 'resources, A>> {
        terminal_value::<A, Root, N>(self.document, self.observed, self.object_range(), name)
    }
}

fn terminal_value<'row, 'source, 'workspace, 'resources, A, Root, const N: usize>(
    document: &'row SourceDocument<'source, 'workspace, 'resources, A>,
    observed: &super::positions::ObservedTerminalFields<N>,
    object: Range<usize>,
    name: &str,
) -> Option<CanonicalStoredValue<'row, 'source, 'workspace, 'resources, A>>
where
    A: ResourceAdmission + ?Sized,
    Root: super::StoredObjectModel<N>,
{
    let span = terminal_span::<Root, N>(observed, object, name)?;
    Some(CanonicalStoredValue { document, span })
}

fn terminal_span<Root: super::StoredObjectModel<N>, const N: usize>(
    observed: &super::positions::ObservedTerminalFields<N>,
    object: Range<usize>,
    name: &str,
) -> Option<Span> {
    let (_, names) = Root::COMPACT_DECLARED_MEMBER?;
    let index = names.iter().position(|candidate| *candidate == name)?;
    let span = observed.range(object.start, object.end, names, index)?;
    Span::from_bounds(span.start, span.end)
}

/// Terminal coordinates moved out of an accepted row's inspection receipt.
#[doc(hidden)]
pub struct CanonicalStoredTerminal<
    'source,
    'workspace,
    'resources,
    A,
    Root,
    const N: usize,
    const FOLLOWING: usize,
> where
    A: ResourceAdmission + ?Sized,
    Root: super::StoredObjectModel<N>,
{
    bytes: &'source [u8],
    memory: &'workspace ScopedMemory<'resources, A>,
    observed: super::positions::ObservedTerminalFields<N>,
    start: u16,
    following: Option<NonZeroU16>,
    model: std::marker::PhantomData<fn() -> Root>,
}

impl<'source, 'workspace, 'resources, A, Root, const N: usize, const FOLLOWING: usize>
    CanonicalStoredTerminal<'source, 'workspace, 'resources, A, Root, N, FOLLOWING>
where
    A: ResourceAdmission + ?Sized,
    Root: super::StoredObjectModel<N>,
{
    /// Scratch for the temporary document while replaying a proved member.
    pub const REPLAY_DOCUMENT_BYTES: usize =
        size_of::<SourceDocument<'source, 'workspace, 'resources, A>>();

    /// Workspace to read a field by its proved ordinal.
    #[doc(hidden)]
    pub const FIELD_BYTES_WORKSPACE: usize = {
        let declared = size_of::<(&Self, &[&str], usize, &str, Option<&&str>)>();
        let locating = size_of::<(
            &Self,
            &super::positions::ObservedTerminalFields<N>,
            &[&str],
            usize,
            u16,
            Option<&u16>,
            Option<&&str>,
        )>();
        let resolved = size_of::<(&Self, (u16, u16), usize, Option<Range<usize>>)>();
        let locating = if locating > resolved {
            locating
        } else {
            resolved
        };
        if declared > locating {
            declared
        } else {
            locating
        }
    };

    /// Workspace to find a request input directly in the verified terminal coordinates.
    #[doc(hidden)]
    pub const REQUEST_INPUT_LITERAL_BYTES: usize = {
        let locating = Self::FIELD_BYTES_WORKSPACE;
        let parsing = size_of::<(&[u8], Option<&[u8]>, &str, Option<&u8>, u8)>();
        if locating > parsing {
            locating
        } else {
            parsing
        }
    };

    /// Original admitted account.
    #[must_use]
    pub const fn memory(&self) -> &'workspace ScopedMemory<'resources, A> {
        self.memory
    }

    /// Complete verified record under the original snapshot borrow.
    #[must_use]
    pub const fn identity_bytes(&self) -> &'source [u8] {
        self.bytes
    }

    /// Complete terminal object's original extent.
    #[must_use]
    pub fn object_range(&self) -> Range<usize> {
        usize::from(self.start)..self.bytes.len() - 1
    }

    /// Borrows the original encoding of a proved field.
    #[must_use]
    pub fn field_bytes(&self, name: &str) -> Option<&'source [u8]> {
        let span = terminal_span::<Root, N>(&self.observed, self.object_range(), name)?;
        self.bytes.get(span.range())
    }

    /// Borrows a field when its ordinal and name agree with the proved declaration.
    #[doc(hidden)]
    #[must_use]
    pub fn field_bytes_at(&self, index: usize, name: &str) -> Option<&'source [u8]> {
        self.bytes.get(self.field_range_at(index, name)?)
    }

    /// Retains only the coordinates of a field in this proved original record.
    #[doc(hidden)]
    #[must_use]
    pub fn field_span_at(&self, index: usize, name: &str) -> Option<CompactStoredSpan> {
        let range = self.field_range_at(index, name)?;
        let span = CompactStoredSpan::from_bounds(range.start, range.end)?;
        self.bytes.get(range)?;
        Some(span)
    }

    fn field_range_at(&self, index: usize, name: &str) -> Option<Range<usize>> {
        let (start, end) = {
            let (_, declared) = Root::COMPACT_DECLARED_MEMBER?;
            if declared.get(index) != Some(&name) {
                return None;
            }
            self.observed.distances(declared, index)?
        };
        let object_end = self.bytes.len().checked_sub(1)?;
        let start = object_end.checked_sub(usize::from(start))?;
        let end = object_end.checked_sub(usize::from(end))?;
        (usize::from(self.start) < start).then_some(start..end)
    }

    /// Borrows a field whose compact object declaration has already been proved.
    /// The caller admits field lookup and supplies the originally declared child model.
    #[doc(hidden)]
    #[must_use]
    pub fn nested_object_at<Child: super::StoredObjectModel<M>, const M: usize>(
        &self,
        index: usize,
        name: &str,
    ) -> Option<CompactStoredObject<'source, Child, M>> {
        if !self.memory.admission().local_source_checkpoint_is_inert() {
            return None;
        }
        let bytes = self.field_bytes_at(index, name)?;
        (bytes.len() <= CompactStoredSpan::MAX_EXTENT
            && bytes.starts_with(b"{")
            && bytes.ends_with(b"}")
            && bytes.starts_with(Child::MEMBER_LITERAL_PREFIX))
        .then_some(CompactStoredObject {
            bytes,
            model: std::marker::PhantomData,
        })
    }

    /// Borrows a canonical request digest without rebuilding the terminal's document.
    /// Active source checks and other request shapes use checked member replay.
    /// The caller can lend an idle part of its original reply on the same
    /// passive account for the duration of this read.
    #[doc(hidden)]
    pub fn request_input_literal(
        &self,
        index: usize,
        phase: &MemoryReservation<'_, 'resources, A>,
        vacant_reply: u64,
    ) -> Option<&'source [u8]> {
        let borrowed = if self.memory.admission().live_memory_admission_is_passive() {
            vacant_reply
        } else {
            0
        };
        if !std::ptr::eq(phase.workspace(), self.memory)
            || phase.retained_bytes().saturating_add(borrowed)
                < Self::REQUEST_INPUT_LITERAL_BYTES as u64
            || !self.memory.admission().local_source_checkpoint_is_inert()
        {
            return None;
        }
        declared_request_input(self.field_bytes_at(index, "request")?)
    }

    /// Replays a field from its directly verified extent.
    /// The caller admits the temporary document before entering this operation.
    pub fn with_field<T>(
        &self,
        name: &str,
        operation: impl FnOnce(CanonicalStoredValue<'_, 'source, 'workspace, 'resources, A>) -> T,
    ) -> Option<T> {
        let span = terminal_span::<Root, N>(&self.observed, self.object_range(), name)?;
        let document = self.document();
        Some(operation(CanonicalStoredValue {
            document: &document,
            span,
        }))
    }

    /// Opens the original following member under the same row's account.
    /// The caller admits the temporary document before entering this operation.
    pub fn with_following<T>(
        &self,
        operation: impl FnOnce(
            super::CanonicalStoredRootMembers<'_, 'source, 'workspace, 'resources, A, N>,
        ) -> T,
    ) -> T {
        let document = self.document();
        operation(CanonicalStoredMembers {
            document: &document,
            positions: self,
            context: super::RootStoredMemberContext,
        })
    }

    /// Whether the original following member begins with a text token.
    #[doc(hidden)]
    pub fn following_is_text(&self) -> bool {
        self.following
            .is_some_and(|position| self.bytes.get(usize::from(position.get()) - 1) == Some(&b'"'))
    }

    /// Workspace for reading a proved following digest without rebuilding the document.
    #[doc(hidden)]
    pub fn following_sha256_workspace() -> usize {
        use precision_binary_model::InputIdentity;
        let checking = checkpoint_reply_bytes::<A, Infallible>()
            + size_of::<(&Self, &ScopedMemory<'_, A>, usize)>();
        let decoding = size_of::<(&ScopedMemory<'_, A>, usize)>()
            + size_of::<Option<&[u8]>>()
            + super::nested::sha256_literal_decode_workspace();
        let delivering = checkpoint_reply_bytes::<A, Infallible>()
            + size_of::<(&ScopedMemory<'_, A>, usize, Option<InputIdentity>)>();
        let selecting = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>()
            + size_of::<Result<ControlFlow<()>, ProjectionError>>()
            + size_of::<(&Self, &ScopedMemory<'_, A>, usize)>();
        let active = decoding.max(delivering) + size_of::<MemoryReservation<'_, '_, A>>();
        checking.max(selecting).max(active).max(size_of::<
            Result<ControlFlow<(), Option<InputIdentity>>, SourceError<A::Error, Infallible>>,
        >())
    }

    /// Reads the exact original following digest under the caller's admitted phase.
    ///
    /// Other spellings remain available to the ordinary checked field replay.
    ///
    /// # Errors
    /// Original source checkpoint or pending projection refusal.
    #[doc(hidden)]
    pub fn read_following_sha256_literal(
        &self,
    ) -> Result<
        ControlFlow<(), Option<precision_binary_model::InputIdentity>>,
        SourceError<A::Error, Infallible>,
    > {
        let Some(position) = self.following else {
            return Ok(ControlFlow::Continue(None));
        };
        let offset = usize::from(position.get()) - 1;
        let memory = self.memory;
        let ControlFlow::Continue(supported) =
            source_checkpoint_support_at::<A, Infallible>(memory, || offset)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if !supported {
            return Ok(ControlFlow::Continue(None));
        }
        let scan = memory.reserve(0);
        if projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _scan = scan.map_err(|source| SourceError::Admission { offset, source })?;
        let value = self
            .bytes
            .get(offset..)
            .and_then(super::member_literal::sha256_literal)
            .and_then(super::nested::decode_sha256_literal);
        Ok(source_checkpoint_at::<A, Infallible>(memory, || offset)?.map_continue(|()| value))
    }

    fn document(&self) -> SourceDocument<'source, 'workspace, 'resources, A> {
        SourceDocument::from_scanned_span(self.bytes, self.memory, 0..self.bytes.len())
    }
}

impl<A, Root, const N: usize, const FOLLOWING: usize> std::fmt::Debug
    for CanonicalStoredTerminal<'_, '_, '_, A, Root, N, FOLLOWING>
where
    A: ResourceAdmission + ?Sized,
    Root: super::StoredObjectModel<N>,
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CanonicalStoredTerminal")
            .field("start", &self.start)
            .field("following", &self.following)
            .finish_non_exhaustive()
    }
}

impl<A, Root, const N: usize, const FOLLOWING: usize> super::positions::PositionSlots<N>
    for CanonicalStoredTerminal<'_, '_, '_, A, Root, N, FOLLOWING>
where
    A: ResourceAdmission + ?Sized,
    Root: super::StoredObjectModel<N>,
{
    fn get(&self, slot: usize) -> Option<SourcePosition> {
        if slot != FOLLOWING {
            return None;
        }
        self.following
            .map(|position| SourcePosition::new(usize::from(position.get()) - 1))
    }
}

impl<A: ResourceAdmission + ?Sized, const N: usize, const M: usize>
    StoredMemberLocations<'_, '_, '_, A, N, M>
{
    fn belongs_to(&self, document: &SourceDocument<'_, '_, '_, A>) -> bool {
        document.checkpoint.is_none()
            && std::ptr::eq(document.bytes, self.source)
            && std::ptr::eq(document.memory, self.account)
    }
}

impl<A: ResourceAdmission + ?Sized, const N: usize, const M: usize> std::fmt::Debug
    for StoredMemberLocations<'_, '_, '_, A, N, M>
{
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredMemberLocations")
            .field("indices", &self.indices)
            .field("positions", &self.positions)
            .field("depth", &self.depth)
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized, const N: usize, const M: usize>
    super::positions::PositionSlots<N> for StoredMemberLocations<'_, '_, '_, A, N, M>
{
    fn get(&self, index: usize) -> Option<SourcePosition> {
        let slot = self.indices.iter().position(|member| *member == index)?;
        self.positions.get(slot)
    }
}

impl<'source, 'workspace, 'resources, A, Root, C>
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root, C>
where
    A: ResourceAdmission + ?Sized,
    Root: SourceModel,
    C: Error + 'static,
{
    /// Selects complete member values of the verified root under its original account.
    ///
    /// # Errors
    /// Original traversal, checkpoint or admission refusal.
    pub fn member_values<const N: usize>(
        &self,
        names: &[&str; N],
    ) -> Selection<'_, 'source, 'workspace, 'resources, A, N, C> {
        select(&self.document, self.document.span().start, names)
    }
}

impl<'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized, Root: SourceModel>
    CanonicalStoredRoot<'source, 'workspace, 'resources, A, Root>
{
    /// Reopens selected members against the same ordinary stored source and account.
    /// The caller admits the returned member view.
    #[doc(hidden)]
    pub fn rebind_members<'row, const N: usize, const M: usize>(
        &'row self,
        locations: &'row StoredMemberLocations<'source, 'workspace, 'resources, A, N, M>,
    ) -> Option<CanonicalStoredMembers<'row, 'source, 'workspace, 'resources, A, N>> {
        locations
            .belongs_to(&self.document)
            .then_some(CanonicalStoredMembers {
                document: &self.document,
                positions: locations,
                context: StoredMemberContext::new(locations.depth, true),
            })
    }

    /// Reopens one original member without rebuilding the complete member view.
    /// The outer option checks the location's authority. The inner option is presence.
    #[doc(hidden)]
    #[must_use]
    pub fn rebind_member<'row, const N: usize, const M: usize>(
        &'row self,
        locations: &StoredMemberLocations<'source, 'workspace, 'resources, A, N, M>,
        index: usize,
    ) -> Option<Option<CanonicalStoredMember<'row, 'source, 'workspace, 'resources, A>>> {
        locations.belongs_to(&self.document).then(|| {
            super::positions::PositionSlots::<N>::get(locations, index).map(|position| {
                CanonicalStoredMember {
                    document: &self.document,
                    position,
                }
            })
        })
    }

    /// Rebinds the positive terminal proof to the original checked row.
    #[doc(hidden)]
    #[must_use]
    pub fn rebind_terminal<'row, const N: usize, const M: usize>(
        &'row self,
        located: &'row StoredTerminalLocations<'source, 'workspace, 'resources, A, Root, N, M>,
    ) -> Option<CanonicalStoredTail<'row, 'source, 'workspace, 'resources, A, Root, N>>
    where
        Root: super::StoredObjectModel<N>,
    {
        Root::COMPACT_DECLARED_MEMBER?;
        let TerminalCoordinates::Observed {
            terminal, fields, ..
        } = &located.coordinates
        else {
            return None;
        };
        if !located.belongs_to(&self.document) {
            return None;
        }
        // The receipt stores the caller's selection slot. The model's
        // declaration order determines the names, independently of that slot.
        let start = u16::try_from(located.position(usize::from(*terminal))?.value()).ok()?;
        Some(CanonicalStoredTail {
            document: &self.document,
            observed: fields,
            start,
            model: std::marker::PhantomData,
        })
    }

    /// Consumes an observed receipt after checking its original source and account.
    #[doc(hidden)]
    #[must_use]
    pub fn bind_observed_terminal<const N: usize, const M: usize, const FOLLOWING: usize>(
        self,
        located: StoredTerminalLocations<'source, 'workspace, 'resources, A, Root, N, M>,
    ) -> Option<CanonicalStoredTerminal<'source, 'workspace, 'resources, A, Root, N, FOLLOWING>>
    where
        Root: super::StoredObjectModel<N>,
    {
        Root::COMPACT_DECLARED_MEMBER?;
        if !located.belongs_to(&self.document)
            || self.document.span() != (0..self.document.bytes.len())
        {
            return None;
        }
        let TerminalCoordinates::Observed {
            terminal, slots, ..
        } = &located.coordinates
        else {
            return None;
        };
        if !slots.contains(&u8::try_from(FOLLOWING).ok()?) || FOLLOWING == usize::from(*terminal) {
            return None;
        }
        let start = u16::try_from(located.position(usize::from(*terminal))?.value()).ok()?;
        let following = match located.position(FOLLOWING) {
            Some(position) => Some(NonZeroU16::new(
                u16::try_from(position.value().checked_add(1)?).ok()?,
            )?),
            None => None,
        };
        let TerminalCoordinates::Observed { fields, .. } = located.coordinates else {
            return None;
        };
        Some(CanonicalStoredTerminal {
            bytes: self.document.bytes,
            memory: self.document.memory,
            observed: fields,
            start,
            following,
            model: std::marker::PhantomData,
        })
    }

    /// Reopens an individually requested member in its original row.
    #[doc(hidden)]
    #[must_use]
    pub fn rebind_terminal_member<'row, const N: usize, const M: usize>(
        &'row self,
        located: &StoredTerminalLocations<'source, 'workspace, 'resources, A, Root, N, M>,
        index: usize,
    ) -> Option<Option<CanonicalStoredMember<'row, 'source, 'workspace, 'resources, A>>>
    where
        Root: super::StoredObjectModel<N>,
    {
        located.belongs_to(&self.document).then(|| {
            located
                .position(index)
                .map(|position| CanonicalStoredMember {
                    document: &self.document,
                    position,
                })
        })
    }

    /// Reopens the requested members before an original field delivery.
    #[doc(hidden)]
    #[must_use]
    pub fn rebind_terminal_members<'row, const N: usize, const M: usize>(
        &'row self,
        located: &'row StoredTerminalLocations<'source, 'workspace, 'resources, A, Root, N, M>,
    ) -> Option<super::CanonicalStoredRootMembers<'row, 'source, 'workspace, 'resources, A, N>>
    where
        Root: super::StoredObjectModel<N>,
    {
        located
            .belongs_to(&self.document)
            .then_some(CanonicalStoredMembers {
                document: &self.document,
                positions: located,
                context: super::RootStoredMemberContext,
            })
    }
}

impl<'source, A: ResourceAdmission + ?Sized, C: Error + 'static>
    SourceDocument<'source, '_, '_, A, C>
{
    /// Locates the original byte range reached by following object member names.
    /// Each selection releases its workspace before the next object is scanned.
    /// An empty path or a missing member returns `None`. The result carries only lexical evidence.
    ///
    /// # Errors
    /// Original source replay, checkpoint or admission refusal.
    pub fn object_member_span(
        &self,
        path: &[&str],
    ) -> SourceFlow<Option<std::ops::Range<usize>>, A::Error, C> {
        self.object_member_span_at(self.span().start, path)
    }

    pub(super) fn object_member_span_at(
        &self,
        offset: usize,
        path: &[&str],
    ) -> SourceFlow<Option<std::ops::Range<usize>>, A::Error, C> {
        let bytes = checked_workspace_size(
            0,
            &[
                size_of::<&Self>(),
                size_of::<&[&str]>(),
                size_of::<std::slice::Iter<'_, &str>>(),
                size_of::<Option<Span>>(),
                size_of::<Selection<'_, 'source, '_, '_, A, 1, C>>(),
                size_of::<
                    Result<
                        ControlFlow<(), Option<std::ops::Range<usize>>>,
                        SourceError<A::Error, Infallible, C>,
                    >,
                >(),
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        )
        .map_err(SourceError::from)?;
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let frame = self.memory.reserve(bytes);
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame.map_err(|source| SourceError::Admission { offset, source })?;
        let mut selected: Option<Span> = None;
        for name in path {
            let offset = selected.map_or(offset, |span| span.start);
            let ControlFlow::Continue(members) = select(self, offset, &[*name])? else {
                return Ok(ControlFlow::Break(()));
            };
            selected = members.and_then(|members| members.spans[0]);
            if selected.is_none() {
                return Ok(ControlFlow::Continue(None));
            }
        }
        Ok(ControlFlow::Continue(selected.map(Span::range)))
    }
}

impl<
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    const N: usize,
    Context: super::StoredFieldsContext,
> CanonicalStoredMembers<'_, 'source, 'workspace, 'resources, A, N, Infallible, Context>
{
    /// Copies only the requested member coordinates out of the verified view.
    /// The caller admits the destination before taking the coordinates.
    #[doc(hidden)]
    pub fn remember_members<const M: usize>(
        &self,
        indices: &'static [usize; M],
    ) -> Option<StoredMemberLocations<'source, 'workspace, 'resources, A, N, M>> {
        if !self.context.is_canonical() || self.document.checkpoint.is_some() {
            return None;
        }
        Some(StoredMemberLocations {
            source: self.document.bytes,
            account: self.document.memory,
            positions: super::positions::StoredPositions::from_slots(|slot| {
                indices
                    .get(slot)
                    .and_then(|&index| self.positions.get(index))
            }),
            indices,
            depth: self.context.depth(),
        })
    }

    /// Moves the original compact terminal proof into the selected receipt.
    /// The enclosing result admits the coordinates as they leave this view.
    #[doc(hidden)]
    pub fn remember_members_with_terminal<Root, const M: usize>(
        &self,
        indices: &'static [usize; M],
        terminal: usize,
    ) -> Option<StoredTerminalLocations<'source, 'workspace, 'resources, A, Root, N, M>>
    where
        Root: super::StoredObjectModel<N>,
    {
        if !self.context.is_canonical()
            || self.document.checkpoint.is_some()
            || self.context.depth() != 1
        {
            return None;
        }
        let mut slots = [0_u8; M];
        for (slot, index) in slots.iter_mut().zip(indices) {
            *slot = u8::try_from(*index).ok()?;
        }
        let observed = Root::COMPACT_DECLARED_MEMBER.and_then(|(_, names)| {
            if !indices.contains(&terminal) {
                return None;
            }
            let slot = u8::try_from(terminal).ok()?;
            let position = self.positions.get(terminal)?;
            self.positions
                .take_proved_terminal_fields(position.value(), names)
                .map(|fields| (slot, fields))
        });
        let coordinates = if let Some((terminal, fields)) = observed {
            let positions = super::positions::CompactStoredPositions::from_slots(|slot| {
                indices
                    .get(slot)
                    .and_then(|&index| self.positions.get(index))
            });
            TerminalCoordinates::Observed {
                slots,
                positions,
                terminal,
                fields,
            }
        } else {
            let positions = super::positions::StoredPositions::from_slots(|slot| {
                indices
                    .get(slot)
                    .and_then(|&index| self.positions.get(index))
            });
            TerminalCoordinates::Replay { slots, positions }
        };
        Some(StoredTerminalLocations {
            source: self.document.bytes,
            account: self.document.memory,
            coordinates,
            root: std::marker::PhantomData,
        })
    }
}

impl<'source, 'workspace, 'resources, A: ResourceAdmission + ?Sized, const N: usize>
    CanonicalStoredMembers<'_, 'source, 'workspace, 'resources, A, N>
{
    /// Selects complete values in an object member of this verified row.
    ///
    /// The original document and account own the scan. A table is available only after canonical
    /// comparison, for an object member present in the verified row.
    ///
    /// # Errors
    /// The original traversal or admission refusal.
    pub fn value_members<const M: usize>(
        &self,
        selected: usize,
        names: &[&str; M],
    ) -> Selection<'_, 'source, 'workspace, 'resources, A, M> {
        self.value_members_with_spans(selected, names)
    }

    /// Whether this source can use the compact span representation throughout a value walk.
    #[doc(hidden)]
    pub fn supports_compact_value_spans(&self) -> bool {
        self.document.bytes.len() <= CompactStoredSpan::MAX_EXTENT
    }

    /// Selects members of a proved value using a representation supported by its document.
    ///
    /// # Errors
    /// The original traversal or admission refusal.
    #[doc(hidden)]
    pub fn value_members_with_spans<const M: usize, S: StoredValueSpan>(
        &self,
        selected: usize,
        names: &[&str; M],
    ) -> Selection<'_, 'source, 'workspace, 'resources, A, M, Infallible, S> {
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if !self.context.is_canonical() {
            return Ok(ControlFlow::Continue(None));
        }
        let Some(offset) = self.positions.get(selected).map(SourcePosition::value) else {
            return Ok(ControlFlow::Continue(None));
        };
        select(self.document, offset, names)
    }
}

#[expect(
    clippy::indexing_slicing,
    reason = "a member slot stays below the number of requested names"
)]
fn select<'row, 'source, 'workspace, 'resources, A, const N: usize, C, S>(
    document: &'row SourceDocument<'source, 'workspace, 'resources, A, C>,
    offset: usize,
    names: &[&str; N],
) -> Selection<'row, 'source, 'workspace, 'resources, A, N, C, S>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    S: StoredValueSpan,
{
    type SelectionState<Span, const COUNT: usize> =
        ([Option<Span>; COUNT], Option<NonZeroUsize>, usize);
    if checkpoint(document, offset)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if document.bytes.len() > S::MAX_EXTENT || document.bytes.get(offset) != Some(&b'{') {
        return Ok(ControlFlow::Continue(None));
    }
    let scanning = size_of::<SelectionState<S, N>>()
        + size_of::<&mut SelectionState<S, N>>()
        + size_of::<MemoryReservation<'_, '_, A>>();
    let delivered = size_of::<CanonicalStoredValues<'_, '_, '_, '_, A, N, C, S>>();
    let handoff = delivered + size_of::<ControlFlow<(), std::ops::Range<usize>>>();
    let bytes = scanning.max(handoff);
    let table = document.memory.reserve(bytes as u64);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let mut table = table.map_err(|source| SourceError::Admission { offset, source })?;
    // The scan owns only its positions and state. The completed object
    // range and the document reference enter the table after the observer.
    let (visited, mut spans) = {
        let mut state: SelectionState<S, N> = ([None; N], None, 0);
        let selected = &mut state;
        let mut inspect =
            move |span: std::ops::Range<usize>, depth, member_name, kind, name: Option<usize>| {
                let (spans, index, start) = &mut *selected;
                if depth == 1 {
                    if member_name {
                        *index = name.and_then(|slot| NonZeroUsize::new(slot + 1));
                    } else if let Some(slot) = *index {
                        let slot = slot.get() - 1;
                        match kind {
                            SourceKind::Array | SourceKind::Object => *start = span.start,
                            SourceKind::Null
                            | SourceKind::Boolean
                            | SourceKind::Number
                            | SourceKind::String => {
                                spans[slot] = S::from_bounds(span.start, span.end);
                                *index = None;
                            }
                            SourceKind::ArrayEnd | SourceKind::ObjectEnd => {
                                spans[slot] = S::from_bounds(*start, span.end);
                                *index = None;
                            }
                            SourceKind::Colon | SourceKind::Comma | SourceKind::End => {}
                        }
                    }
                }
                ControlFlow::Continue(())
            };
        let visited = visit_members(document, offset, names, &mut inspect)?;
        (visited, state.0)
    };
    let ControlFlow::Continue(object) = visited else {
        return Ok(ControlFlow::Break(()));
    };
    let object =
        S::from_bounds(object.start, object.end).ok_or(SourceError::UnreportedTypedFailure)?;
    for index in 0..N {
        if let Some(first) = names[..index].iter().position(|name| *name == names[index]) {
            spans[index] = spans[first];
        }
    }
    let retired = table.shrink((bytes - delivered) as u64);
    debug_assert!(retired);
    let values = CanonicalStoredValues {
        document,
        spans,
        object,
        _reservation: table,
    };
    Ok(checkpoint(document, offset)?.map_continue(|()| Some(values)))
}

type MemberVisitor<'visitor> = dyn FnMut(std::ops::Range<usize>, usize, bool, SourceKind, Option<usize>) -> ControlFlow<()>
    + 'visitor;

fn visit_members<A, const N: usize, C>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    names: &[&str; N],
    inspect: &mut MemberVisitor<'_>,
) -> SourceFlow<std::ops::Range<usize>, A::Error, C>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    let Some(original) = document.checkpoint else {
        return visit_members_without_checkpoint(document, offset, names, inspect)
            .map_err(SourceError::with_checkpoint_error);
    };
    let boundary_reply = size_of::<
        Result<
            ControlFlow<(), std::ops::Range<usize>>,
            precision_wire_model::TypedFailureBoundaryError<SourceError<A::Error, Infallible, C>>,
        >,
    >();
    let boundary_bytes = size_of::<precision_wire_model::TypedFailureCapture>() + boundary_reply;
    let checkpoint_preflight =
        size_of::<Result<(), A::Error>>() + size_of::<Result<ControlFlow<()>, ProjectionError>>();
    let scan_bytes = checked_workspace_size(
        0,
        &[
            size_of::<Option<SourceError<A::Error, Infallible, C>>>(),
            size_of::<
                Result<
                    ControlFlow<(), std::ops::Range<usize>>,
                    SourceError<A::Error, Infallible, C>,
                >,
            >(),
            size_of::<CheckedSourceEvent<'_>>().max(checkpoint_preflight),
            size_of::<&mut MemoryReservation<'_, '_, A>>(),
            boundary_bytes,
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<(
                &SourceDocument<'_, '_, '_, A, C>,
                &[&str; N],
                &mut Option<SourceError<A::Error, Infallible, C>>,
                &mut MemberVisitor<'_>,
            )>(),
        ],
    )
    .map_err(SourceError::from)?;
    let scan = document.memory.reserve(scan_bytes);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let mut scan = scan.map_err(|source| SourceError::Admission { offset, source })?;
    let mut failure = None;
    let mut checked = |span: std::ops::Range<usize>, depth, member_name, kind, name| {
        match checkpoint(document, span.start) {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return ControlFlow::Break(()),
            Err(source) => {
                failure = Some(source);
                return ControlFlow::Break(());
            }
        }
        inspect(span, depth, member_name, kind, name)
    };
    let scanned = precision_wire_model::with_typed_failure_scope(|capture| {
        // The typed boundary result is still vacant during the source
        // checkpoint. The scan has its own intermediate source reply.
        document.checked_member_scan(
            offset,
            original,
            capture,
            &mut scan,
            boundary_reply,
            &mut |event, check| {
                let kind = SourceKind::from(&event.token);
                let name = match event.token {
                    justjson::CheckedToken::String(text)
                        if event.depth == 1 && event.member_name =>
                    {
                        let Ok(index) = checked_name_index(text, names, check) else {
                            return ControlFlow::Break(());
                        };
                        index
                    }
                    _ => None,
                };
                checked(event.span, event.depth, event.member_name, kind, name)
            },
        )
    })
    .map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            SourceError::UnreportedTypedFailure
        }
    });
    if let Some(source) = failure {
        return Err(source);
    }
    match scanned {
        Err(SourceError::Stopped { .. })
            if projection_checkpoint()
                .map_err(SourceError::from)?
                .is_break() =>
        {
            Ok(ControlFlow::Break(()))
        }
        other => other,
    }
}

fn visit_members_without_checkpoint<A, const N: usize, C>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    names: &[&str; N],
    inspect: &mut MemberVisitor<'_>,
) -> Result<ControlFlow<(), std::ops::Range<usize>>, SourceError<A::Error, Infallible>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
{
    type Reply<A> = Result<ControlFlow<()>, SourceError<A, Infallible>>;
    type Completed<A> = Result<ControlFlow<(), std::ops::Range<usize>>, SourceError<A, Infallible>>;
    let reply = size_of::<Reply<A::Error>>().max(size_of::<Completed<A::Error>>());
    // Name selection consumes the original token before its offset is checked.
    let literal_name = size_of::<SourceEvent<'_>>()
        + size_of::<std::slice::Iter<'_, &str>>()
        + size_of::<(&str, &&str)>()
        + size_of::<Option<usize>>();
    // An escaped name consumes the event. Only its string and original
    // location survive into the admission, and a refusal consumes the string.
    let escaped_setup = escaped_member_setup_bytes::<A>();
    let boundary = size_of::<(
        std::ops::Range<usize>,
        usize,
        bool,
        SourceKind,
        Option<usize>,
    )>();
    let token = size_of::<SourceEvent<'_>>() + size_of::<(SourceKind, Option<usize>)>();
    let phases = literal_name
        .max(escaped_setup + boundary)
        .max(token)
        .max(reply + boundary);
    let bytes = checked_workspace_size(
        phases as u64,
        &[
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<(
                &SourceDocument<'_, '_, '_, A, C>,
                &[&str; N],
                &mut MemberVisitor<'_>,
                &mut MemoryReservation<'_, '_, A>,
            )>(),
        ],
    )
    .map_err(SourceError::from)?;
    let frame = document.memory.reserve(bytes);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = frame.map_err(|source| SourceError::Admission { offset, source })?;
    let scanned = visit_source_reporting(
        document.bytes,
        document.memory,
        SourceMode::Subvalue { offset },
        &mut |event| {
            let (span, depth, member_name, kind, name) = {
                let SourceEvent {
                    span,
                    token,
                    member_name,
                    depth,
                } = event;
                let kind = SourceKind::from(&token);
                let name = match token {
                    #[expect(
                        clippy::single_match_else,
                        reason = "the two spellings of a name are two arms of equal standing"
                    )]
                    Token::String(text) if depth == 1 && member_name => match text.as_str() {
                        Some(literal) => names.iter().position(|expected| *expected == literal),
                        None => {
                            let ControlFlow::Continue(index) =
                                select_escaped_member_name(&mut frame, span.start, names, text)?
                            else {
                                return Ok(ControlFlow::Break(()));
                            };
                            index
                        }
                    },
                    _ => None,
                };
                (span, depth, member_name, kind, name)
            };
            if source_checkpoint(document.memory, span.start)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            Ok(inspect(span, depth, member_name, kind, name))
        },
    );
    match scanned {
        Err(SourceError::Stopped { .. })
            if projection_checkpoint()
                .map_err(SourceError::from)?
                .is_break() =>
        {
            Ok(ControlFlow::Break(()))
        }
        other => other.map(ControlFlow::Continue),
    }
}

fn escaped_member_setup_bytes<A: ResourceAdmission + ?Sized>() -> usize {
    let reply = (size_of::<justjson::JsonString<'_>>() + size_of::<Result<(), A::Error>>())
        .max(
            size_of::<Result<justjson::JsonString<'_>, A::Error>>()
                + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>(),
        )
        .max(size_of::<
            Result<ControlFlow<(), Option<usize>>, SourceError<A::Error, Infallible>>,
        >());
    reply + size_of::<(&mut MemoryReservation<'_, '_, A>, usize, &[&str], u64)>()
}

fn select_escaped_member_name<A>(
    frame: &mut MemoryReservation<'_, '_, A>,
    offset: usize,
    names: &[&str],
    text: justjson::JsonString<'_>,
) -> Result<ControlFlow<(), Option<usize>>, SourceError<A::Error, Infallible>>
where
    A: ResourceAdmission + ?Sized,
{
    // The library decoder borrows the original token. Both iterators retire
    // before the visitor advances the original checkpoint at this offset.
    let extra = checked_workspace_size(
        0,
        &[
            decoded_iterator_bytes(|| text.decoded()),
            size_of::<std::str::Chars<'_>>(),
            size_of::<std::slice::Iter<'_, &str>>(),
        ],
    )
    .map_err(SourceError::from)?;
    let admitted = frame.grow(extra).map(|()| text);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let text = admitted.map_err(|source| SourceError::Admission { offset, source })?;
    let index = names
        .iter()
        .position(|expected| text.decoded().eq(expected.chars()));
    let retired = frame.shrink(extra);
    debug_assert!(retired);
    Ok(ControlFlow::Continue(index))
}

fn decoded_iterator_bytes<Decoded: Iterator<Item = char>>(_: impl FnOnce() -> Decoded) -> usize {
    size_of::<Decoded>()
}

fn prepare_position_scan<
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    Positions,
>(
    document: &SourceDocument<'_, 'workspace, 'resources, A, C>,
    offset: usize,
    unadmitted_positions: usize,
) -> SourceFlow<Option<MemoryReservation<'workspace, 'resources, A>>, A::Error, C> {
    if document.bytes.get(offset) != Some(&b'{') {
        return Ok(ControlFlow::Continue(None));
    }
    let bytes = checked_workspace_size(
        0,
        &[
            unadmitted_positions,
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<(Option<NonZeroUsize>, usize, MemberOrder)>(),
            size_of::<(
                &mut Positions,
                &mut Option<NonZeroUsize>,
                &mut usize,
                &mut MemberOrder,
            )>(),
        ],
    )
    .map_err(SourceError::from)?;
    let table = document.memory.reserve(bytes);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(Some(table.map_err(|source| {
        SourceError::Admission { offset, source }
    })?)))
}

/// Replies held by the caller while an admitted position scan takes custody.
pub(super) fn position_scan_reply_bytes<A: ResourceAdmission + ?Sized, C: Error + 'static>() -> usize
{
    type Frame<'scope, 'resources, A> = MemoryReservation<'scope, 'resources, A>;
    let admitting = size_of::<(
        Result<Frame<'_, '_, A>, A::Error>,
        Result<ControlFlow<()>, ProjectionError>,
    )>();
    let received = size_of::<
        Result<ControlFlow<(), Option<Frame<'_, '_, A>>>, SourceError<A::Error, Infallible, C>>,
    >();
    checkpoint_reply_bytes::<A, C>()
        .max(admitting)
        .max(received)
}

fn scan_positions<A: ResourceAdmission + ?Sized, const N: usize, C: Error + 'static>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    members: &[&str; N],
    require_complete: bool,
    positions: &mut impl super::positions::FieldwisePositions<N>,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>> {
    let mut order = MemberOrder::Complete;
    let mut index = None;
    let mut next_slot = 0;
    let mut inspect =
        |span: std::ops::Range<usize>, depth, member_name, kind, name: Option<usize>| {
            if depth != 1 {
                return ControlFlow::Continue(());
            }
            if member_name {
                index = name.and_then(|slot| NonZeroUsize::new(slot + 1));
                if kind == SourceKind::String {
                    match name {
                        Some(slot) if slot >= next_slot => {
                            if slot != next_slot && order == MemberOrder::Complete {
                                order = MemberOrder::WithOmissions;
                            }
                            next_slot = slot + 1;
                        }
                        _ => order = MemberOrder::Different,
                    }
                }
            } else if matches!(
                kind,
                SourceKind::Array
                    | SourceKind::Object
                    | SourceKind::Null
                    | SourceKind::Boolean
                    | SourceKind::Number
                    | SourceKind::String
            ) && let Some(slot) = index.take()
            {
                positions.set(slot.get() - 1, Some(SourcePosition::new(span.start)));
            }
            ControlFlow::Continue(())
        };
    if visit_members(document, offset, members, &mut inspect)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    for (index, member) in members.iter().enumerate() {
        if let Some(first) = members.iter().take(index).position(|name| name == member) {
            positions.set(index, positions.get(first));
        }
    }
    if next_slot != N && order == MemberOrder::Complete {
        order = MemberOrder::WithOmissions;
    }
    let supported = order == MemberOrder::Complete
        || (!require_complete && order == MemberOrder::WithOmissions);
    Ok(checkpoint(document, offset)?.map_continue(|()| supported))
}

fn select_positions<A: ResourceAdmission + ?Sized, const N: usize, C: Error + 'static>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    members: &[&str; N],
    require_complete: bool,
) -> SourceFlow<Option<super::StoredPositions<N>>, A::Error, C> {
    if checkpoint(document, offset)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _table = match prepare_position_scan::<A, C, super::StoredPositions<N>>(
        document,
        offset,
        size_of::<super::StoredPositions<N>>(),
    )? {
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        ControlFlow::Continue(None) => return Ok(ControlFlow::Continue(None)),
        ControlFlow::Continue(Some(table)) => table,
    };
    let mut positions = super::StoredPositions::empty();
    Ok(
        scan_positions(document, offset, members, require_complete, &mut positions)?
            .map_continue(|supported| supported.then_some(positions)),
    )
}

/// Selects a complete object layout into the caller's already admitted positions.
pub(super) fn scan_declared_positions<A, C, Positions, const N: usize>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    members: &[&str; N],
    positions: &mut Positions,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    Positions: super::positions::FieldwisePositions<N>,
{
    scan_positions_into(document, offset, members, true, positions)
}

/// Selects ordered members, with omissions, into the caller's admitted positions.
pub(super) fn scan_ordered_positions<A, C, Positions, const N: usize>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    members: &[&str; N],
    positions: &mut Positions,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    Positions: super::positions::FieldwisePositions<N>,
{
    scan_positions_into(document, offset, members, false, positions)
}

/// Which original path proved the positions of a selected nested declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SelectedObjectLayout {
    Unsupported,
    Ordinary,
    Observed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SelectedSourceSupport {
    Unavailable,
    Active,
    Inert(u8),
}

/// Selects a nested declaration under the original account's checkpoint contract.
pub(super) fn scan_selected_object_positions<A, Positions, const N: usize>(
    document: &SourceDocument<'_, '_, '_, A>,
    offset: usize,
    members: &[&str; N],
    (observed_end, original_support): (Option<u16>, Option<SelectedSourceSupport>),
    positions: &mut Positions,
    frame: &mut MemoryReservation<'_, '_, A>,
    reply_bytes: usize,
) -> Result<ControlFlow<(), SelectedObjectLayout>, SourceError<A::Error, Infallible>>
where
    A: ResourceAdmission + ?Sized,
    Positions: super::positions::FieldwisePositions<N>,
{
    let ordinary = |flow: ControlFlow<(), bool>| {
        flow.map_continue(|complete| {
            if complete {
                SelectedObjectLayout::Ordinary
            } else {
                SelectedObjectLayout::Unsupported
            }
        })
    };
    if document.checkpoint.is_some() {
        return scan_declared_positions(document, offset, members, positions).map(ordinary);
    }
    let support = match original_support {
        Some(supported) => ControlFlow::Continue(supported != SelectedSourceSupport::Unavailable),
        None => source_checkpoint_support_at::<A, Infallible>(document.memory, || offset)?,
    };
    match support {
        ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        ControlFlow::Continue(true) => {
            if let Some(end) = observed_end {
                if document
                    .memory
                    .admission()
                    .local_source_checkpoint_is_inert()
                    && let Ok(start) = u16::try_from(offset)
                    && inert_observed_positions_workspace::<A, Positions, N>() <= reply_bytes
                {
                    if projection_checkpoint()?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    let complete = select_inert_observed_positions::<Positions, N>(
                        document.bytes,
                        start,
                        end,
                        positions,
                    );
                    if projection_checkpoint()?.is_break() {
                        return Ok(ControlFlow::Break(()));
                    }
                    if !complete {
                        return Err(SourceError::UnreportedTypedFailure);
                    }
                    return Ok(ControlFlow::Continue(SelectedObjectLayout::Observed));
                }
                return replay_observed_declared_positions(
                    document,
                    offset,
                    end,
                    positions,
                    frame,
                    reply_bytes,
                )
                .map(|flow| {
                    flow.map_continue(|complete| {
                        if complete {
                            SelectedObjectLayout::Observed
                        } else {
                            SelectedObjectLayout::Unsupported
                        }
                    })
                });
            }
            declared_subvalue_positions_into(
                document,
                offset,
                members,
                positions,
                frame,
                reply_bytes,
            )
            .map(ordinary)
        }
        ControlFlow::Continue(false) => {
            scan_positions_after_checkpoint(document, offset, members, true, positions)
                .map(ordinary)
        }
    }
}

pub(super) fn inert_observed_position_scan_bytes<
    Positions: super::positions::FieldwisePositions<N>,
    const N: usize,
>() -> usize {
    size_of::<(
        &[u8],
        &mut Positions,
        (u16, u16, u16, u16),
        (u8, bool, bool, bool),
    )>() + Positions::OBSERVED_POSITION_ARGUMENT_BYTES
}

fn inert_observed_positions_workspace<A, Positions, const N: usize>() -> usize
where
    A: ResourceAdmission + ?Sized,
    Positions: super::positions::FieldwisePositions<N>,
{
    let scanning = inert_observed_position_scan_bytes::<Positions, N>();
    let returning = size_of::<
        Result<ControlFlow<(), SelectedObjectLayout>, SourceError<A::Error, Infallible>>,
    >();
    let checking = size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    scanning.max(returning).max(checking)
}

/// Selects positions in the grammar's proven object without repeating inert
/// provider checks. Quoted bytes cannot change the object's depth.
pub(super) fn select_inert_observed_positions<Positions, const N: usize>(
    source: &[u8],
    start: u16,
    end: u16,
    positions: &mut Positions,
) -> bool
where
    Positions: super::positions::FieldwisePositions<N>,
{
    if start >= end || usize::from(end) > source.len() {
        return false;
    }
    let mut offset = start;
    let mut depth = 0_u16;
    let mut slot = 0_u16;
    let mut value_next = false;
    let mut quoted = false;
    let mut escaped = false;
    while offset < end {
        let Some(&byte) = source.get(usize::from(offset)) else {
            return false;
        };
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
        } else {
            if value_next && !byte.is_ascii_whitespace() {
                if usize::from(slot) >= N {
                    return false;
                }
                if positions.set_observed_position(slot, offset).is_none() {
                    return false;
                }
                slot += 1;
                value_next = false;
            }
            match byte {
                b'"' => quoted = true,
                b'{' | b'[' => depth += 1,
                b'}' | b']' => {
                    let Some(parent) = depth.checked_sub(1) else {
                        return false;
                    };
                    depth = parent;
                }
                b':' if depth == 1 => value_next = true,
                _ => {}
            }
        }
        offset += 1;
    }
    depth == 0 && !value_next && !quoted && usize::from(slot) == N
}

/// Replays the original token checkpoints of a child whose names the grammar already proved.
#[expect(
    clippy::indexing_slicing,
    reason = "the layout cursor returns token starts within the bytes"
)]
fn replay_observed_declared_positions<A, Positions, const N: usize>(
    document: &SourceDocument<'_, '_, '_, A>,
    start: usize,
    end: u16,
    positions: &mut Positions,
    frame: &mut MemoryReservation<'_, '_, A>,
    reply_bytes: usize,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>>
where
    A: ResourceAdmission + ?Sized,
    Positions: super::positions::FieldwisePositions<N>,
{
    let bytes = document
        .bytes
        .get(start..usize::from(end))
        .ok_or(SourceError::UnreportedTypedFailure)?;
    let scanning = size_of::<Option<u16>>() + size_of::<(&[u8], &mut usize, usize, usize)>();
    let checking = checkpoint_reply_bytes::<A, Infallible>() + size_of::<u16>();
    let live = checked_workspace_size(
        0,
        &[
            scanning.max(checking),
            size_of::<(
                &[u8],
                usize,
                &mut Positions,
                &mut MemoryReservation<'_, '_, A>,
            )>(),
            size_of::<(u64, u16, u16, u16, bool)>(),
        ],
    )
    .map_err(SourceError::from)?;
    let extra = live.saturating_sub(reply_bytes as u64);
    if extra != 0 {
        let admitted = frame.grow(extra);
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(|source| SourceError::Admission {
            offset: start,
            source,
        })?;
    }
    let mut cursor = 0_u16;
    let mut depth = 0_u16;
    let mut slot = 0_u16;
    let mut value_next = false;
    loop {
        let token = {
            let mut next = usize::from(cursor);
            let token = next_proved_layout_token(bytes, &mut next, |token, _| token);
            // Both endpoints of the proved child are inside the compact document.
            cursor = u16::try_from(next).map_err(|_| SourceError::UnreportedTypedFailure)?;
            token
                .map(u16::try_from)
                .transpose()
                .map_err(|_| SourceError::UnreportedTypedFailure)?
        };
        let Some(token) = token else {
            break;
        };
        if source_checkpoint_at::<A, Infallible>(document.memory, || start + usize::from(token))?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let first = bytes[usize::from(token)];
        if value_next {
            if usize::from(slot) >= N {
                return Err(SourceError::UnreportedTypedFailure);
            }
            positions.set(
                usize::from(slot),
                Some(SourcePosition::new(start + usize::from(token))),
            );
            slot += 1;
            value_next = false;
        } else if depth == 1 && first == b':' {
            value_next = true;
        }
        match first {
            b'[' | b'{' => depth += 1,
            b']' | b'}' => depth -= 1,
            _ => {}
        }
    }
    if depth != 0 || value_next || usize::from(cursor) != bytes.len() || usize::from(slot) != N {
        return Err(SourceError::UnreportedTypedFailure);
    }
    let released = frame.shrink(extra);
    debug_assert!(released);
    Ok(source_checkpoint::<A, Infallible>(document.memory, start)?.map_continue(|()| true))
}

fn scan_positions_into<A, C, Positions, const N: usize>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    members: &[&str; N],
    require_complete: bool,
    positions: &mut Positions,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    Positions: super::positions::FieldwisePositions<N>,
{
    if checkpoint(document, offset)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    scan_positions_after_checkpoint(document, offset, members, require_complete, positions)
}

fn scan_positions_after_checkpoint<A, C, Positions, const N: usize>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    members: &[&str; N],
    require_complete: bool,
    positions: &mut Positions,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>>
where
    A: ResourceAdmission + ?Sized,
    C: Error + 'static,
    Positions: super::positions::FieldwisePositions<N>,
{
    let _scan = match prepare_position_scan::<A, C, Positions>(document, offset, 0)? {
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        ControlFlow::Continue(None) => return Ok(ControlFlow::Continue(false)),
        ControlFlow::Continue(Some(scan)) => scan,
    };
    scan_positions(document, offset, members, require_complete, positions)
}

/// Advances the proved token cursor and returns the fields the caller uses.
fn next_proved_layout_token<Output>(
    bytes: &[u8],
    cursor: &mut usize,
    select: impl FnOnce(usize, bool) -> Output,
) -> Option<Output> {
    let tail = bytes.get(*cursor..)?;
    let whitespace = |byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r');
    let Some(leading) = tail.iter().position(|byte| !whitespace(*byte)) else {
        *cursor = bytes.len();
        return None;
    };
    let start = *cursor + leading;
    let mut end = start + 1;
    let mut escaped = false;
    match *bytes.get(start)? {
        b'"' => loop {
            let byte = *bytes.get(end)?;
            end += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    escaped = true;
                    // Validated escapes cannot place an unescaped delimiter
                    // in the byte immediately after the slash.
                    end += 1;
                }
                _ => {}
            }
        },
        b'[' | b']' | b'{' | b'}' | b':' | b',' => {}
        _ => {
            end = bytes
                .get(end..)?
                .iter()
                .position(|byte| whitespace(*byte) || matches!(*byte, b',' | b']' | b'}'))
                .map_or(bytes.len(), |length| end + length);
        }
    }
    *cursor = end;
    Some(select(start, escaped))
}

/// Resolves an escaped name using the original decoder after locating its proved extent.
fn select_proved_layout_name<A: ResourceAdmission + ?Sized>(
    frame: &mut MemoryReservation<'_, '_, A>,
    offset: usize,
    members: &[&str],
    raw: &[u8],
    available: usize,
) -> Result<ControlFlow<(), Option<usize>>, SourceError<A::Error, Infallible>> {
    use justjson::parser::Tokenizer;

    type Lexed<'source> = Option<Result<(std::ops::Range<usize>, Token<'source>), justjson::Error>>;
    let lexical = size_of::<Tokenizer<'_, false>>() + size_of::<Lexed<'_>>();
    let selecting = escaped_member_setup_bytes::<A>();
    let extra = lexical.max(selecting).saturating_sub(available) as u64;
    if extra != 0 {
        let admitted = frame.grow(extra);
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(|source| SourceError::Admission { offset, source })?;
    }
    let selected = (|| {
        let lexed = Tokenizer::for_json_bytes(raw)
            .next_with_span()
            .ok_or(SourceError::UnreportedTypedFailure)?;
        let (_, token) = lexed.map_err(|source| SourceError::Lexical {
            offset: offset + source.offset(),
            source,
        })?;
        let Token::String(text) = token else {
            return Err(SourceError::UnreportedTypedFailure);
        };
        select_escaped_member_name(frame, offset, members, text)
    })();
    if extra != 0 {
        let released = frame.shrink(extra);
        debug_assert!(released);
    }
    selected
}

/// Both the layout verdict and its initial and final checkpoints use this grant.
pub(super) fn declared_selection_reply_bytes<A: ResourceAdmission + ?Sized>() -> usize {
    size_of::<Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>>>()
        .max(checkpoint_reply_bytes::<A, Infallible>() + size_of::<bool>())
}

const SAFE_UNSIGNED_DIGITS: usize =
    precision_decimal_integer::MAX_SAFE_JSON_INTEGER.ilog10() as usize + 1;
#[expect(
    clippy::indexing_slicing,
    reason = "the index counts down from the length"
)]
const SAFE_UNSIGNED_DECIMAL: [u8; SAFE_UNSIGNED_DIGITS] = {
    let mut output = [b'0'; SAFE_UNSIGNED_DIGITS];
    let mut value = precision_decimal_integer::MAX_SAFE_JSON_INTEGER.unsigned_abs();
    let mut index = output.len();
    while index != 0 {
        index -= 1;
        output[index] += (value % 10) as u8;
        value /= 10;
    }
    output
};

pub(super) fn canonical_scalar_object_step(
    schema: &super::positions::CompactScalarMember,
    step: u8,
    token: &[u8],
) -> Option<bool> {
    let member = usize::from(step / 4);
    match step % 4 {
        0 => {
            let literal = token.strip_prefix(b"\"")?.strip_suffix(b"\"")?;
            (literal == schema.1.get(member)?.as_bytes() && !literal.contains(&b'\\'))
                .then_some(false)
        }
        1 => (token == b":").then_some(false),
        2 => match schema.2.get(member)? {
            super::StoredScalar::UnsignedNumber => {
                canonical_unsigned_digits(token).then_some(false)
            }
            super::StoredScalar::Sha256 => super::member_literal::sha256_literal(token)
                .is_some_and(|literal| literal.len() == token.len())
                .then_some(false),
            super::StoredScalar::DecimalString => {
                let [b'"', digits @ .., b'"'] = token else {
                    return None;
                };
                canonical_decimal_digits(digits).then_some(false)
            }
        },
        _ if member + 1 == schema.1.len() => (token == b"}").then_some(true),
        _ => (token == b",").then_some(false),
    }
}

fn canonical_unsigned_digits(bytes: &[u8]) -> bool {
    if bytes.len() > SAFE_UNSIGNED_DIGITS || !canonical_digit_syntax(bytes) {
        return false;
    }
    bytes.len() < SAFE_UNSIGNED_DIGITS || bytes <= SAFE_UNSIGNED_DECIMAL.as_slice()
}

fn canonical_decimal_digits(bytes: &[u8]) -> bool {
    const LIMIT: &[u8; 20] = b"18446744073709551615";
    if bytes.len() > LIMIT.len() || !canonical_digit_syntax(bytes) {
        return false;
    }
    bytes.len() < LIMIT.len() || bytes <= LIMIT.as_slice()
}

fn canonical_digit_syntax(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && (bytes.len() == 1 || bytes.first() != Some(&b'0'))
        && bytes.iter().all(u8::is_ascii_digit)
}

/// Replays the original layout checkpoints after the grammar supplied every exact position.
#[cfg(test)]
pub(super) fn checkpoint_declared_layout<
    A: ResourceAdmission + ?Sized,
    P: super::positions::FieldwisePositions<N>,
    const N: usize,
>(
    bytes: &[u8],
    start: u16,
    positions: &mut P,
    available_reply: usize,
    frame: &mut MemoryReservation<'_, '_, A>,
) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible>> {
    checkpoint_declared_layout_in::<A, P, N, false>(bytes, start, positions, available_reply, frame)
}

/// A scalar object the layout pass is inside: its schema, the start of its bytes and the step reached.
type ActiveObject = (&'static super::positions::CompactScalarMember, u16, u8);

/// Where one token of the layout pass lies.
#[derive(Clone, Copy)]
struct TokenPlace {
    /// First byte of the token, from the start of the declared bytes.
    relative: u16,
    /// End of the token, from the start of the declared bytes.
    cursor: u16,
    /// First byte of the token, in the document.
    offset: u16,
    /// No byte lies between this token and the one before it.
    adjacent: bool,
}

/// Live bytes of one pass over a declared layout: its scan state beside the largest of its checks.
fn declared_layout_workspace<A, P, const N: usize, const SEPARATE_SCALARS: bool>()
-> Result<u64, ProjectionError>
where
    A: ResourceAdmission + ?Sized,
    P: super::positions::FieldwisePositions<N>,
{
    let scan = size_of::<Option<u16>>() + size_of::<(&[u8], usize, &mut usize)>();
    let check = checkpoint_reply_bytes::<A, Infallible>()
        + size_of::<u16>()
        + if !SEPARATE_SCALARS && !P::SCALAR_OBJECTS.is_empty() {
            size_of::<u16>()
        } else {
            0
        };
    let selecting = if P::OBSERVES_LITERALS {
        let locating = size_of::<Option<SourcePosition>>();
        let slicing = size_of::<(std::ops::Range<usize>, &[u8])>();
        let validating = size_of::<(&[u8], u8)>()
            + size_of::<std::slice::Iter<'_, u8>>().max(size_of::<(
                &[u8; precision_binary_model::SHA256_HEX_CHARS + 2],
                u8,
                u8,
            )>());
        size_of::<(u16, u16, u16)>() + locating.max(slicing).max(validating)
    } else {
        0
    };
    let nested = if SEPARATE_SCALARS || P::SCALAR_OBJECTS.is_empty() {
        0
    } else {
        let matching = size_of::<(&super::positions::CompactScalarMember, &[u8], u8, usize)>()
            + size_of::<std::slice::Iter<'_, u8>>().max(size_of::<Option<(u64, &[u8])>>());
        let selecting = size_of::<std::slice::Iter<'_, super::positions::CompactScalarMember>>()
            + size_of::<(
                Option<&super::positions::CompactScalarMember>,
                Option<SourcePosition>,
            )>();
        matching.max(selecting)
    };
    checked_workspace_size(
        scan.max(check).max(selecting).max(nested) as u64,
        &[
            size_of::<(&[u8], u16, u16, &mut MemoryReservation<'_, '_, A>)>(),
            if P::OBSERVES_LITERALS {
                size_of::<(&mut P, u16)>()
            } else {
                0
            },
            if SEPARATE_SCALARS || P::SCALAR_OBJECTS.is_empty() {
                0
            } else {
                size_of::<(Option<ActiveObject>, u16)>()
            },
        ],
    )
}

/// Follows the canonical scalar object that `token` continues or opens, and records its length once it closes.
fn follow_scalar_object<P, const N: usize>(
    object: &mut Option<ActiveObject>,
    token: &[u8],
    at: TokenPlace,
    positions: &mut P,
) where
    P: super::positions::FieldwisePositions<N>,
{
    if let Some((schema, beginning, step)) = object.take() {
        *object = if at.adjacent {
            match canonical_scalar_object_step(schema, step, token) {
                Some(true) => {
                    if let Ok(length) = u8::try_from(at.cursor - beginning) {
                        positions.record_scalar_object(schema.0, length);
                    }
                    None
                }
                Some(false) => step.checked_add(1).map(|next| (schema, beginning, next)),
                None => None,
            }
        } else {
            None
        };
    }
    if token == b"{"
        && let Some(schema) = P::SCALAR_OBJECTS.iter().find(|schema| {
            positions
                .get(schema.0)
                .is_some_and(|position| position.value() == usize::from(at.offset))
        })
    {
        *object = Some((schema, at.relative, 0));
    }
}

/// Replays the same grammar checkpoints, retiring the token cursor before scalar proofs.
#[expect(
    clippy::indexing_slicing,
    reason = "the token bounds lie within the declared bytes"
)]
pub(super) fn checkpoint_declared_layout_in<
    A: ResourceAdmission + ?Sized,
    P: super::positions::FieldwisePositions<N>,
    const N: usize,
    const SEPARATE_SCALARS: bool,
>(
    bytes: &[u8],
    start: u16,
    positions: &mut P,
    available_reply: usize,
    frame: &mut MemoryReservation<'_, '_, A>,
) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible>> {
    let memory = frame.workspace();
    positions.scalar_objects_verified(false);
    if source_checkpoint::<A, Infallible>(memory, usize::from(start))?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if SEPARATE_SCALARS && memory.admission().local_source_checkpoint_is_inert() {
        return checkpoint_inert_layout(bytes, start, positions, available_reply, frame);
    }
    let live =
        declared_layout_workspace::<A, P, N, SEPARATE_SCALARS>().map_err(SourceError::from)?;
    let extra = live.saturating_sub(available_reply as u64);
    let admitted = frame.grow(extra);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| SourceError::Admission {
        offset: usize::from(start),
        source,
    })?;
    // Only a proved compact layout uses this replay. The scanner widens the
    // cursor for the individual step and retires it before each checkpoint.
    let mut cursor = 0_u16;
    let mut slot = 0_u16;
    let mut object: Option<ActiveObject> = None;
    loop {
        let previous = cursor;
        let token = {
            let mut next = usize::from(cursor);
            // A token start precedes its checked compact end.
            let token =
                next_proved_layout_token(bytes, &mut next, |offset, _| u16::try_from(offset));
            cursor = u16::try_from(next).map_err(|_| SourceError::UnreportedTypedFailure)?;
            token
                .transpose()
                .map_err(|_| SourceError::UnreportedTypedFailure)?
        };
        let Some(relative) = token else {
            break;
        };
        let offset = start
            .checked_add(relative)
            .ok_or(SourceError::UnreportedTypedFailure)?;
        if P::OBSERVES_LITERALS
            && positions
                .get(usize::from(slot))
                .is_some_and(|position| position.value() == usize::from(offset))
        {
            positions.record_literal(
                usize::from(slot),
                &bytes[usize::from(relative)..usize::from(cursor)],
            );
            slot = slot
                .checked_add(1)
                .ok_or(SourceError::UnreportedTypedFailure)?;
        }
        if source_checkpoint_at::<A, Infallible>(memory, || usize::from(offset))?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if !SEPARATE_SCALARS && !P::SCALAR_OBJECTS.is_empty() {
            let token = &bytes[usize::from(relative)..usize::from(cursor)];
            let at = TokenPlace {
                relative,
                cursor,
                offset,
                adjacent: previous == relative,
            };
            follow_scalar_object(&mut object, token, at, positions);
        }
    }
    if usize::from(cursor) != bytes.len() {
        return Err(SourceError::UnreportedTypedFailure);
    }
    let released = frame.shrink(extra);
    debug_assert!(released);
    if SEPARATE_SCALARS
        && !P::SCALAR_OBJECTS.is_empty()
        && prove_declared_scalar_objects(bytes, start, positions, available_reply, frame)?
            .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let terminal = source_checkpoint::<A, Infallible>(memory, usize::from(start));
    positions.scalar_objects_verified(matches!(terminal, Ok(ControlFlow::Continue(()))));
    terminal
}

fn checkpoint_inert_layout<A, P, const N: usize>(
    bytes: &[u8],
    start: u16,
    positions: &mut P,
    available_reply: usize,
    frame: &mut MemoryReservation<'_, '_, A>,
) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible>>
where
    A: ResourceAdmission + ?Sized,
    P: super::positions::FieldwisePositions<N>,
{
    // The local provider cannot refuse or change state. Retain the original
    // pair of projection checkpoints for each token, without a provider reply.
    let traversal = size_of::<(&[u8], usize, &mut MemoryReservation<'_, '_, A>)>();
    let step = (size_of::<(usize, &mut usize)>() + size_of::<Option<()>>())
        .max(size_of::<Result<ControlFlow<()>, ProjectionError>>());
    let extra = (traversal + step).saturating_sub(available_reply) as u64;
    let admitted = frame.grow(extra);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| SourceError::Admission {
        offset: usize::from(start),
        source,
    })?;
    let mut cursor = 0;
    let walked = (|| {
        while next_proved_layout_token(bytes, &mut cursor, |_, _| ()).is_some() {
            if projection_checkpoint()?.is_break() || projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok::<_, ProjectionError>(ControlFlow::Continue(()))
    })();
    let released = frame.shrink(extra);
    debug_assert!(released);
    if walked.map_err(SourceError::from)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if cursor != bytes.len() {
        return Err(SourceError::UnreportedTypedFailure);
    }
    if P::OBSERVES_LITERALS {
        let proved = if positions.has_grammar_literals() {
            projection_checkpoint().map_err(SourceError::from)?
        } else {
            prove_declared_root_literals(bytes, start, positions, available_reply, frame)?
        };
        if proved.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    if !P::SCALAR_OBJECTS.is_empty() {
        let proved = if positions.has_grammar_literals() {
            projection_checkpoint().map_err(SourceError::from)?
        } else {
            prove_declared_scalar_objects(bytes, start, positions, available_reply, frame)?
        };
        if proved.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    let terminal = source_checkpoint::<A, Infallible>(frame.workspace(), usize::from(start));
    positions.scalar_objects_verified(matches!(terminal, Ok(ControlFlow::Continue(()))));
    terminal
}

#[expect(
    clippy::indexing_slicing,
    reason = "the token bounds lie within the declared bytes"
)]
fn prove_declared_root_literals<A, P, const N: usize>(
    bytes: &[u8],
    start: u16,
    positions: &mut P,
    available_reply: usize,
    frame: &mut MemoryReservation<'_, '_, A>,
) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible>>
where
    A: ResourceAdmission + ?Sized,
    P: super::positions::FieldwisePositions<N>,
{
    let selecting = size_of::<Option<SourcePosition>>() + size_of::<usize>();
    let scanning = size_of::<(usize, &mut usize, Option<bool>)>();
    let checking = size_of::<&[u8]>()
        + size_of::<std::slice::Iter<'_, u8>>().max(size_of::<
            Option<&[u8; precision_binary_model::SHA256_HEX_CHARS + 2]>,
        >());
    let retained = size_of::<(&[u8], &mut P, &mut MemoryReservation<'_, '_, A>, u16, u16)>();
    let workspace = retained + selecting.max(scanning).max(checking);
    let extra = workspace.saturating_sub(available_reply) as u64;
    let admitted = frame.grow(extra);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| SourceError::Admission {
        offset: usize::from(start),
        source,
    })?;
    let proved = (|| {
        for slot in 0..u16::try_from(N).map_err(|_| SourceError::UnreportedTypedFailure)? {
            let Some(position) = positions.get(usize::from(slot)) else {
                break;
            };
            let offset = position
                .value()
                .checked_sub(usize::from(start))
                .ok_or(SourceError::UnreportedTypedFailure)?;
            let mut end = offset;
            if next_proved_layout_token(bytes, &mut end, |relative, _| relative == offset)
                != Some(true)
            {
                return Err(SourceError::UnreportedTypedFailure);
            }
            positions.record_literal(usize::from(slot), &bytes[offset..end]);
        }
        Ok(ControlFlow::Continue(()))
    })();
    let released = frame.shrink(extra);
    debug_assert!(released);
    proved
}

fn prove_declared_scalar_objects<A, P, const N: usize>(
    bytes: &[u8],
    start: u16,
    positions: &mut P,
    available_reply: usize,
    frame: &mut MemoryReservation<'_, '_, A>,
) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible>>
where
    A: ResourceAdmission + ?Sized,
    P: super::positions::FieldwisePositions<N>,
{
    type Schema = super::positions::CompactScalarMember;
    let discovering = size_of::<Option<SourcePosition>>() + size_of::<Option<&[u8]>>();
    let digit_scan = size_of::<std::slice::Iter<'_, u8>>() + size_of::<Option<usize>>();
    let member_name = size_of::<&str>() + size_of::<std::str::Bytes<'_>>();
    let scalar = if const { scalar_objects_use_decimal(P::SCALAR_OBJECTS) } {
        digit_scan.max(crate::codec::native_size(
            super::member_literal::NUMBER_SCRATCH,
        ))
    } else {
        digit_scan
    };
    let retained = size_of::<(&[u8], u16, &mut P, &mut MemoryReservation<'_, '_, A>, usize)>();
    let cursor = size_of::<(&Schema, &[u8], u8, u8)>();
    let workspace = checked_workspace_size(
        0,
        &[retained, discovering.max(cursor + member_name.max(scalar))],
    )
    .map_err(SourceError::from)?;
    let extra = workspace.saturating_sub(available_reply as u64);
    let admitted = frame.grow(extra);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| SourceError::Admission {
        offset: usize::from(start),
        source,
    })?;
    let mut slot = 0;
    while let Some(schema) = P::SCALAR_OBJECTS.get(slot) {
        slot += 1;
        let Some(source) = positions
            .get(schema.0)
            .and_then(|position| position.value().checked_sub(usize::from(start)))
            .and_then(|offset| bytes.get(offset..))
        else {
            continue;
        };
        if let Some(length) = proved_scalar_object_length(source, schema) {
            positions.record_scalar_object(schema.0, length);
        }
    }
    let released = frame.shrink(extra);
    debug_assert!(released);
    Ok(ControlFlow::Continue(()))
}

const fn scalar_objects_use_decimal(schemas: &[super::positions::CompactScalarMember]) -> bool {
    let mut rest = schemas;
    while let [schema, following @ ..] = rest {
        let mut scalars = schema.2;
        while let [scalar, unread @ ..] = scalars {
            if matches!(scalar, super::StoredScalar::DecimalString) {
                return true;
            }
            scalars = unread;
        }
        rest = following;
    }
    false
}

fn proved_scalar_object_length(
    source: &[u8],
    schema: &super::positions::CompactScalarMember,
) -> Option<u8> {
    use super::{
        StoredScalar,
        member_literal::{declared_member_value, sha256_literal},
    };

    // The positions table stores scalar proof extents in one byte.
    let input = u8::try_from(source.len()).unwrap_or(u8::MAX);
    let source = source.get(..usize::from(input))?;
    let count = u8::try_from(schema.1.len()).ok()?;
    if count == 0 || schema.1.len() != schema.2.len() {
        return None;
    }
    let mut rest = source.strip_prefix(b"{")?;
    for slot in 0..count {
        let index = usize::from(slot);
        rest = declared_member_value(rest, schema.1.get(index)?, slot == 0)?;
        rest = match schema.2.get(index)? {
            StoredScalar::UnsignedNumber => {
                let end = rest.iter().position(|byte| !byte.is_ascii_digit())?;
                let (digits, tail) = rest.split_at_checked(end)?;
                canonical_unsigned_digits(digits).then_some(tail)?
            }
            StoredScalar::Sha256 => rest.get(sha256_literal(rest)?.len()..)?,
            StoredScalar::DecimalString => {
                let (_, tail) = super::element::read_canonical_decimal(rest.strip_prefix(b"\"")?)?;
                tail.strip_prefix(b"\"")?
            }
        };
    }
    let remaining = rest.strip_prefix(b"}")?;
    u8::try_from(remaining.len())
        .ok()
        .and_then(|remaining| input.checked_sub(remaining))
}

/// Selects ordered top-level positions from a fully validated, immutable document.
pub(super) fn declared_positions_into<A: ResourceAdmission + ?Sized, const N: usize>(
    bytes: &[u8],
    start: usize,
    members: &[&str; N],
    positions: &mut impl super::positions::FieldwisePositions<N>,
    frame: &mut MemoryReservation<'_, '_, A>,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
    replay_declared_positions::<A, N, false>(
        bytes,
        start,
        members,
        positions,
        frame,
        declared_selection_reply_bytes::<A>(),
    )
}

/// Selects an original object after taking its source checkpoint.
fn declared_subvalue_positions_into<A: ResourceAdmission + ?Sized, const N: usize>(
    document: &SourceDocument<'_, '_, '_, A>,
    start: usize,
    members: &[&str; N],
    positions: &mut impl super::positions::FieldwisePositions<N>,
    frame: &mut MemoryReservation<'_, '_, A>,
    reply_bytes: usize,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
    let bytes = document
        .bytes
        .get(start..)
        .ok_or(SourceError::UnreportedTypedFailure)?;
    replay_declared_positions::<A, N, true>(bytes, start, members, positions, frame, reply_bytes)
}

#[expect(
    clippy::indexing_slicing,
    reason = "the layout cursor returns token bounds within the bytes"
)]
fn replay_declared_positions<
    A: ResourceAdmission + ?Sized,
    const N: usize,
    const SUBVALUE: bool,
>(
    bytes: &[u8],
    start: usize,
    members: &[&str; N],
    positions: &mut impl super::positions::FieldwisePositions<N>,
    frame: &mut MemoryReservation<'_, '_, A>,
    reply_bytes: usize,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
    enum Selected {
        Name(bool),
        Value,
        Other,
    }

    let memory = frame.workspace();
    if !SUBVALUE && source_checkpoint::<A, Infallible>(memory, start)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if bytes.first() != Some(&b'{') {
        return Ok(ControlFlow::Continue(false));
    }
    #[expect(clippy::size_of_ref, reason = "the account holds the borrow itself")]
    let (live, phase) =
        declared_replay_bytes::<A, N>(size_of_val(&positions), size_of::<(usize, u8, Selected)>())
            .map_err(SourceError::from)?;
    let extra = live.saturating_sub(reply_bytes as u64);
    let admitted = frame.grow(extra);
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(|source| SourceError::Admission {
        offset: start,
        source,
    })?;

    let mut cursor = 0;
    let mut depth = 0_usize;
    let mut name_next = true;
    let mut slot = Some(0);
    while let Some((token, escaped)) =
        next_proved_layout_token(bytes, &mut cursor, |token, escaped| (token, escaped))
    {
        let offset = start + token;
        let first = bytes[token];
        let selected = if depth != 1 {
            Selected::Other
        } else if name_next && first == b'"' {
            let raw = &bytes[token..cursor];
            let matched = if escaped {
                let ControlFlow::Continue(index) =
                    select_proved_layout_name(frame, offset, members, raw, phase)?
                else {
                    return Ok(ControlFlow::Break(()));
                };
                slot.is_some() && slot == index
            } else {
                slot.and_then(|index| members.get(index))
                    .is_some_and(|name| name.as_bytes() == &raw[1..raw.len() - 1])
            };
            Selected::Name(matched)
        } else if !name_next && !matches!(first, b':' | b',' | b']' | b'}') {
            Selected::Value
        } else {
            Selected::Other
        };
        if source_checkpoint::<A, Infallible>(memory, offset)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        match selected {
            Selected::Name(matched) => {
                name_next = false;
                if !matched {
                    slot = None;
                }
            }
            Selected::Value => {
                name_next = true;
                if let Some(index) = slot {
                    positions.set(index, Some(SourcePosition::new(offset)));
                    slot = Some(index + 1);
                }
            }
            Selected::Other => {}
        }
        match first {
            b'[' | b'{' => depth += 1,
            b']' | b'}' => depth -= 1,
            _ => {}
        }
        if SUBVALUE && depth == 0 {
            break;
        }
    }
    if depth != 0 || (!SUBVALUE && cursor != bytes.len()) {
        return Err(SourceError::UnreportedTypedFailure);
    }
    let supported = name_next && slot == Some(N);
    let released = frame.shrink(extra);
    debug_assert!(released);
    Ok(source_checkpoint::<A, Infallible>(memory, start)?.map_continue(|()| supported))
}

fn declared_replay_bytes<A: ResourceAdmission + ?Sized, const N: usize>(
    positions_bytes: usize,
    checking_state: usize,
) -> Result<(u64, usize), precision_wire_model::ProjectionError> {
    let scanning =
        size_of::<Option<(usize, bool)>>() + size_of::<(&[u8], &mut usize, usize, usize)>();
    let checking = checking_state + checkpoint_reply_bytes::<A, Infallible>();
    let phase = scanning.max(checking);
    let live = checked_workspace_size(
        0,
        &[
            phase,
            size_of::<(&[u8], usize, usize, usize, bool, Option<usize>)>(),
            size_of::<(
                &precision_resource_bounds::ScopedMemory<'_, A>,
                &[&str; N],
                &mut MemoryReservation<'_, '_, A>,
            )>(),
            positions_bytes,
        ],
    )?;
    Ok((live, phase))
}

pub(super) fn declared_positions<
    A: ResourceAdmission + ?Sized,
    const N: usize,
    C: Error + 'static,
>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    members: &[&str; N],
) -> SourceFlow<Option<super::StoredPositions<N>>, A::Error, C> {
    select_positions(document, offset, members, true)
}

pub(super) fn ordered_positions<
    A: ResourceAdmission + ?Sized,
    const N: usize,
    C: Error + 'static,
>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
    members: &[&str; N],
) -> SourceFlow<Option<super::StoredPositions<N>>, A::Error, C> {
    select_positions(document, offset, members, false)
}

pub(super) fn checkpoint<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    document: &SourceDocument<'_, '_, '_, A, C>,
    offset: usize,
) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible, C>> {
    source_checkpoint(document.memory, offset)
}

pub(super) fn source_checkpoint<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    memory: &precision_resource_bounds::ScopedMemory<'_, A>,
    offset: usize,
) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible, C>> {
    source_checkpoint_at::<A, C>(memory, || offset)
}

/// The provider result can coexist with the later projection arbitration.
pub(super) fn checkpoint_reply_bytes<A: ResourceAdmission + ?Sized, C: Error + 'static>() -> usize {
    let arbitration = size_of::<Option<Result<(), A::Error>>>()
        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>();
    arbitration.max(size_of::<
        Result<ControlFlow<()>, SourceError<A::Error, Infallible, C>>,
    >())
}

pub(super) fn source_checkpoint_at<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    memory: &precision_resource_bounds::ScopedMemory<'_, A>,
    offset: impl FnOnce() -> usize,
) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible, C>> {
    source_checkpoint_support_at::<A, C>(memory, offset).map(|flow| flow.map_continue(|_| ()))
}

pub(super) fn source_checkpoint_support_at<A: ResourceAdmission + ?Sized, C: Error + 'static>(
    memory: &precision_resource_bounds::ScopedMemory<'_, A>,
    offset: impl FnOnce() -> usize,
) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible, C>> {
    if projection_checkpoint()
        .map_err(SourceError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let checked = memory.admission().local_source_checkpoint();
    match projection_checkpoint() {
        Err(source) => {
            drop(checked);
            return Err(SourceError::from(source));
        }
        Ok(ControlFlow::Break(())) => {
            drop(checked);
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(())) => {}
    }
    let supplied = checked
        .transpose()
        .map_err(|source| SourceError::Admission {
            offset: offset(),
            source,
        })?;
    Ok(ControlFlow::Continue(supplied.is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, io};

    #[test]
    fn inert_selection_skips_quoted_punctuation_and_nested_members() {
        use super::super::positions::{CompactStoredPositions, FieldwisePositions};
        let object = br#"{"first": ["\"}:[]", [{"inner":13}]], "second": null}"#;
        let mut positions = CompactStoredPositions::<2>::empty();
        assert!(select_inert_observed_positions::<_, 2>(
            object,
            0,
            u16::try_from(object.len()).unwrap(),
            &mut positions,
        ));
        assert_eq!(object[positions.get(0).unwrap().value()], b'[');
        assert_eq!(&object[positions.get(1).unwrap().value()..], b"null}");
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    #[test]
    fn declared_layout_keeps_literal_rules_and_original_offsets() {
        struct RefusingSink;
        impl EmissionSink for RefusingSink {
            fn accept(&mut self, _: &[u8]) -> Result<(), EmissionError> {
                Err(EmissionError::ReplayChanged)
            }
        }
        const COUNTS: &[&str] = &[
            "claims",
            "reads",
            "references",
            "refusals",
            "return_queries",
            "return_reads",
        ];
        const COUNT_SCALARS: &[super::super::StoredScalar] =
            &[super::super::StoredScalar::UnsignedNumber; 6];
        const EVIDENCE_NAMES: &[&str] = &["address", "digest"];
        const EVIDENCE_SCALARS: &[super::super::StoredScalar] =
            &[super::super::StoredScalar::Sha256; 2];
        struct CountsLayout;
        impl super::super::positions::CompactLayout for CountsLayout {
            const SCALAR_OBJECTS: &'static [super::super::positions::CompactScalarMember] = &[
                (0, COUNTS, COUNT_SCALARS),
                (1, EVIDENCE_NAMES, EVIDENCE_SCALARS),
            ];
        }
        use super::super::positions::{
            FieldwisePositions, ObservedStoredPositions, PositionSlots, ProvedLiteral,
        };
        use crate::codec::{ByteSink, EmissionError, EmissionMode, EmissionSink, ModelSourceError};
        use precision_resource_bounds::{
            DiagnosticContinuation, DiagnosticReservations, ResourceBound, ResourceBoundError,
            ResourceBounds, ScopedMemory,
        };

        #[derive(Default)]
        struct Checkpoints {
            bounds: ResourceBounds,
            count: Cell<u8>,
            refuse: Cell<Option<u8>>,
        }

        impl ResourceAdmission for Checkpoints {
            type Error = ResourceBoundError;
            type Registration = ();

            fn resource_refusal(&self, cause: Self::Error) -> Self::Error {
                cause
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
                registration: &mut (),
            ) -> Result<(), Self::Error> {
                self.bounds
                    .admit_source_scratch(current, additional, registration)
            }

            fn local_source_checkpoint(&self) -> Option<Result<(), Self::Error>> {
                if let Some(refuse) = self.refuse.get() {
                    let next = self.count.get() + 1;
                    self.count.set(next);
                    if next == refuse {
                        return Some(Err(ResourceBoundError::LimitReached {
                            bound: ResourceBound::PassTimeBudget,
                            limit: 1,
                            attempted: 2,
                        }));
                    }
                }
                Some(Ok(()))
            }

            fn prepare_diagnostic_retention(
                &self,
                reservations: DiagnosticReservations<'_, '_>,
                resume: &mut DiagnosticContinuation<'_>,
            ) -> Result<(), Self::Error> {
                self.bounds
                    .prepare_diagnostic_retention(reservations, resume)
            }
        }

        let digest = "a".repeat(precision_binary_model::SHA256_HEX_CHARS);
        let source = format!(
            " \t{{\"a\":42,\"b\":1e2,\"c\":9007199254740992,\"d\":\"{digest}\",\"e\":null}}"
        );
        let bytes = source.as_bytes();
        let admission = Checkpoints::default();
        let memory = ScopedMemory::new(&admission);
        let document = SourceDocument::parse(bytes, &memory).unwrap();
        let span = document.span();
        let ControlFlow::Continue(Some(located)) =
            declared_positions(&document, span.start, &["a", "b", "c", "d", "e"]).unwrap()
        else {
            panic!("the original object positions were not found");
        };
        let mut positions = ObservedStoredPositions::<5>::empty();
        for (slot, position) in located.iter().enumerate() {
            positions.set(slot, position);
        }
        let selection = size_of_val(&positions)
            + size_of::<MemoryReservation<'_, '_, Checkpoints>>()
            + declared_selection_reply_bytes::<Checkpoints>()
            + size_of::<usize>();
        let mut frame = memory.reserve(selection as u64).unwrap();
        let start = u16::try_from(span.start).unwrap();
        assert!(
            checkpoint_declared_layout::<Checkpoints, _, 5>(
                &bytes[span],
                start,
                &mut positions,
                declared_selection_reply_bytes::<Checkpoints>() + size_of::<usize>(),
                &mut frame,
            )
            .unwrap()
            .is_continue()
        );
        let (first, length) = positions
            .proved_literal(0, ProvedLiteral::Unsigned)
            .unwrap();
        let first = usize::from(first.get()) - 1;
        assert_eq!(first, located.get(0).unwrap().value());
        assert_eq!(&bytes[first..first + usize::from(length)], b"42");
        assert_eq!(positions.proved_literal(1, ProvedLiteral::Unsigned), None);
        assert_eq!(positions.proved_literal(2, ProvedLiteral::Unsigned), None);
        assert!(
            positions
                .proved_literal(3, ProvedLiteral::Sha256 { nullable: false })
                .is_some()
        );
        assert_eq!(positions.proved_literal(3, ProvedLiteral::Unsigned), None);
        assert_eq!(
            positions.proved_literal(4, ProvedLiteral::Sha256 { nullable: false }),
            None
        );
        assert_eq!(
            positions
                .proved_literal(4, ProvedLiteral::Sha256 { nullable: true })
                .map(|(_, length)| usize::from(length)),
            Some(b"null".len()),
        );

        let members = super::super::CanonicalStoredMembers {
            document: &document,
            positions: &positions,
            context: StoredMemberContext::new(1, false),
        };
        for stopped in [1, 2, 3] {
            admission.count.set(0);
            admission.refuse.set(Some(stopped));
            let mut sink = ByteSink::default();
            let refused = members
                .project_unsigned_number(0, Some((EmissionMode::Record, &mut sink)))
                .unwrap_err();
            assert!(
                matches!(refused, ModelSourceError::Source { source: SourceError::Admission {
                offset, source: ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassTimeBudget, limit: 1, attempted: 2,
                },
            } } if offset == first)
            );
            assert_eq!(admission.count.get(), stopped);
            assert_eq!(
                sink.into_bytes().as_slice(),
                if stopped == 3 {
                    b"42".as_slice()
                } else {
                    b"".as_slice()
                }
            );
        }

        admission.count.set(0);
        let refused = members
            .project_unsigned_number(0, Some((EmissionMode::Record, &mut RefusingSink)))
            .unwrap_err();
        assert!(matches!(
            refused,
            ModelSourceError::Visitor {
                source: EmissionError::ReplayChanged
            }
        ));
        assert_eq!(admission.count.get(), 2);
        admission.refuse.set(None);
        let mut sink = ByteSink::default();
        assert_eq!(
            members
                .project_sha256_literal::<Infallible>(
                    3,
                    false,
                    Some((EmissionMode::Record, &mut sink))
                )
                .unwrap(),
            Some(precision_wire_model::Projection::Completed),
        );
        assert_eq!(sink.into_bytes(), format!("\"{digest}\"").into_bytes());

        let decimal_schema: super::super::positions::CompactScalarMember =
            (0, &["value"], &[super::super::StoredScalar::DecimalString]);
        for (token, canonical) in [
            (br#""0""#.as_slice(), true),
            (br#""18446744073709551615""#.as_slice(), true),
            (br#""18446744073709551616""#.as_slice(), false),
            (br#""01""#.as_slice(), false),
            (br#""\u0031""#.as_slice(), false),
        ] {
            assert_eq!(
                canonical_scalar_object_step(&decimal_schema, 2, token),
                canonical.then_some(false)
            );
        }
        let object = r#"{"claims":0,"reads":9007199254740991,"references":1,"refusals":2,"return_queries":3,"return_reads":4}"#;
        let evidence = format!(r#"{{"address":"{digest}","digest":"{digest}"}}"#);
        let passive = precision_resource_bounds::ResourceBounds::default();
        let passive_memory = ScopedMemory::new(&passive);
        for (counts, accepts) in [
            (object.to_owned(), true),
            (
                object.replace("9007199254740991", "9007199254740992"),
                false,
            ),
            (object.replace(r#""claims":0"#, r#""claims":0e0"#), false),
            (object.replace(r#""claims":0"#, r#""claims":-0"#), false),
            (object.replace(r#""reads":"#, r#""reads": "#), false),
            (object.replace(r#""reads""#, r#""\u0072eads""#), false),
            (object.replace(r#""refusals":2,"#, ""), false),
            (
                object.replace(r#""return_reads":4"#, r#""extra":4,"return_reads":4"#),
                false,
            ),
        ] {
            let parent = format!(" \t{{\"counts\":{counts},\"evidence\":{evidence}}}");
            let bytes = parent.as_bytes();
            let document = SourceDocument::parse(bytes, &memory).unwrap();
            let span = document.span();
            let start = u16::try_from(span.start).unwrap();
            let offset = span.start + br#"{"counts":"#.len();
            let evidence_offset = offset + counts.len() + br#","evidence":"#.len();
            let mut coordinates = ObservedStoredPositions::<2, CountsLayout>::empty();
            coordinates.set(0, Some(SourcePosition::new(offset)));
            coordinates.set(1, Some(SourcePosition::new(evidence_offset)));
            let reply = declared_selection_reply_bytes::<Checkpoints>() + size_of::<usize>();
            let selection = size_of_val(&coordinates)
                + size_of::<MemoryReservation<'_, '_, Checkpoints>>()
                + reply;
            let mut frame = memory.reserve(selection as u64).unwrap();
            assert!(
                checkpoint_declared_layout::<Checkpoints, _, 2>(
                    &bytes[span.clone()],
                    start,
                    &mut coordinates,
                    reply,
                    &mut frame,
                )
                .unwrap()
                .is_continue()
            );
            let proved = coordinates.proved_scalar_object(0, COUNTS, COUNT_SCALARS);
            assert_eq!(proved.is_some(), accepts);
            let mut separated = ObservedStoredPositions::<2, CountsLayout>::empty();
            separated.set(0, Some(SourcePosition::new(offset)));
            separated.set(1, Some(SourcePosition::new(evidence_offset)));
            let separate_reply = declared_selection_reply_bytes::<
                precision_resource_bounds::ResourceBounds,
            >() + size_of::<usize>();
            let workspace = size_of_val(&separated)
                + size_of::<MemoryReservation<'_, '_, precision_resource_bounds::ResourceBounds>>()
                + separate_reply;
            let mut separate_frame = passive_memory.reserve(workspace as u64).unwrap();
            assert!(
                checkpoint_declared_layout_in::<_, _, 2, true>(
                    &bytes[span.clone()],
                    start,
                    &mut separated,
                    separate_reply,
                    &mut separate_frame,
                )
                .unwrap()
                .is_continue()
            );
            assert_eq!(
                separated.proved_scalar_object(0, COUNTS, COUNT_SCALARS),
                proved
            );
            assert_eq!(
                separated.proved_scalar_object(1, EVIDENCE_NAMES, EVIDENCE_SCALARS),
                coordinates.proved_scalar_object(1, EVIDENCE_NAMES, EVIDENCE_SCALARS),
            );
            assert!(
                coordinates
                    .proved_scalar_object(0, &["unsupported"], COUNT_SCALARS)
                    .is_none()
            );
            assert!(
                coordinates
                    .proved_scalar_object(1, EVIDENCE_NAMES, COUNT_SCALARS)
                    .is_none()
            );
            let (at, length) = coordinates
                .proved_scalar_object(1, EVIDENCE_NAMES, EVIDENCE_SCALARS)
                .unwrap();
            let at = usize::from(at.get()) - 1;
            assert_eq!(at, evidence_offset);
            assert_eq!(&bytes[at..at + usize::from(length)], evidence.as_bytes());
            if let Some((at, length)) = proved {
                let at = usize::from(at.get()) - 1;
                assert_eq!(at, offset);
                assert_eq!(&bytes[at..at + usize::from(length)], counts.as_bytes());

                let tokens =
                    justjson::parser::Tokenizer::<false>::for_json_bytes(&bytes[span.clone()])
                        .count();
                admission.count.set(0);
                admission
                    .refuse
                    .set(Some(u8::try_from(tokens + 2).unwrap()));
                coordinates.set(0, Some(SourcePosition::new(offset)));
                let stopped = checkpoint_declared_layout::<Checkpoints, _, 2>(
                    &bytes[span.clone()],
                    start,
                    &mut coordinates,
                    reply,
                    &mut frame,
                );
                assert!(
                    matches!(stopped, Err(SourceError::Admission { offset, .. }) if offset == span.start)
                );
                assert!(
                    coordinates
                        .proved_scalar_object(0, COUNTS, COUNT_SCALARS)
                        .is_none()
                );
                assert!(
                    coordinates
                        .proved_scalar_object(1, EVIDENCE_NAMES, EVIDENCE_SCALARS)
                        .is_none()
                );
                admission.refuse.set(None);
            }
        }
    }

    #[test]
    fn proved_layout_cursor_keeps_the_original_token_extents() {
        use justjson::parser::Tokenizer;
        use precision_resource_bounds::{ResourceBounds, ScopedMemory};

        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let inputs = [
            br#" { "a" : ["escaped\\\"quote", {"\u0062":-1.25e+3}], "c":false, "d":null } "#
                .as_slice(),
            br#"{"a":"\uD834\uDD1E","b":1E-6,"c":true,"d":[{},[]]}"#,
            "{\"clé\":\"🦀\",\"b\":\"\\t\\r\\n\"}".as_bytes(),
        ];
        for input in inputs {
            let document = SourceDocument::parse(input, &memory).unwrap();
            let bytes = &input[document.span()];
            let mut original = Tokenizer::<false>::for_json_bytes(bytes);
            let mut cursor = 0;
            while let Some(token) = original.next_with_span() {
                let (range, _) = token.unwrap();
                let start = next_proved_layout_token(bytes, &mut cursor, |start, _| start).unwrap();
                assert_eq!(start..cursor, range);
            }
            assert!(next_proved_layout_token(bytes, &mut cursor, |_, _| ()).is_none());
            assert_eq!(cursor, bytes.len());
        }
    }

    #[test]
    fn declared_subvalue_selection_stops_at_the_original_closing_delimiter() {
        use super::super::positions::{CompactStoredPositions, FieldwisePositions};
        use precision_resource_bounds::ResourceBounds;

        let bounds = ResourceBounds::default();
        let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
        let start = br#"{"before":0,"nested":"#.len();
        for (source, name, observed) in [
            (
                br#"{"before":0,"nested":{"\u0061":{"b":[true]},"b":false},"after":{"a":1,"b":2}}"#
                    .as_slice(),
                br#"{"\u0061":"#.as_slice(),
                false,
            ),
            (
                br#"{"before":0,"nested":{"a":{"b":[true]},"b":false},"after":{"a":1,"b":2}}"#
                    .as_slice(),
                br#"{"a":"#.as_slice(),
                true,
            ),
        ] {
            let document = SourceDocument::parse(source, &memory).unwrap();
            let a = start + name.len();
            let b = a + br#"{"b":[true]},"b":"#.len();
            let endpoint = observed.then_some(u16::try_from(b + b"false}".len()).unwrap());
            let mut positions = CompactStoredPositions::<2>::empty();
            let reply = declared_selection_reply_bytes::<ResourceBounds>();
            let selection = size_of_val(&positions)
                + size_of::<MemoryReservation<'_, '_, ResourceBounds>>()
                + reply;
            let mut frame = memory.reserve(selection as u64).unwrap();
            assert_eq!(
                scan_selected_object_positions(
                    &document,
                    start,
                    &["a", "b"],
                    (endpoint, None),
                    &mut positions,
                    &mut frame,
                    reply,
                )
                .unwrap(),
                ControlFlow::Continue(if observed {
                    SelectedObjectLayout::Observed
                } else {
                    SelectedObjectLayout::Ordinary
                }),
            );
            assert_eq!(positions.get(0), Some(SourcePosition::new(a)));
            assert_eq!(positions.get(1), Some(SourcePosition::new(b)));
            assert!(source[a..].starts_with(br#"{"b":[true]}"#));
            assert!(source[b..].starts_with(b"false"));
            assert_eq!(memory.retained_bytes(), selection as u64);
        }
    }

    #[test]
    fn declared_positions_keep_value_starts_and_record_distinct_omission_order() {
        use super::super::positions::{CompactStoredPositions, FieldwisePositions};

        let bounds = precision_resource_bounds::ResourceBounds::default();
        let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let names = ["a", "b", "c"];
        let complete = br#"{"a":{"b":0},"b":[false],"c":13}"#;
        let row = SourceDocument::parse(complete, &memory).unwrap();
        let ControlFlow::Continue(Some(positions)) = declared_positions(&row, 0, &names).unwrap()
        else {
            panic!("complete declaration did not report positions");
        };
        for (position, prefix) in positions.iter().zip([b"{".as_slice(), b"[", b"13"]) {
            assert!(complete[position.unwrap().value()..].starts_with(prefix));
        }
        let escaped =
            SourceDocument::parse(br#"{"\u0061":true,"b":false,"c":13}"#, &memory).unwrap();
        let ControlFlow::Continue(Some(positions)) =
            declared_positions(&escaped, 0, &names).unwrap()
        else {
            panic!("an escaped declared name did not report its original position");
        };
        assert_eq!(positions.get(0).map(SourcePosition::value), Some(10));
        let mut nested_positions = CompactStoredPositions::<3>::empty();
        let nested = memory
            .reserve(size_of_val(&nested_positions) as u64)
            .unwrap();
        assert_eq!(
            scan_declared_positions(&escaped, 0, &names, &mut nested_positions).unwrap(),
            ControlFlow::Continue(true),
        );
        assert_eq!(nested_positions.get(0), positions.get(0));
        drop(nested);
        let mut shared_positions = super::super::StoredPositions::<3>::empty();
        let selection_bytes = size_of_val(&shared_positions)
            + size_of::<MemoryReservation<'_, '_, precision_resource_bounds::ResourceBounds>>()
            + declared_selection_reply_bytes::<precision_resource_bounds::ResourceBounds>();
        let mut frame = memory.reserve(selection_bytes as u64).unwrap();
        let selected = declared_positions_into(
            &escaped.bytes[escaped.span()],
            escaped.span().start,
            &names,
            &mut shared_positions,
            &mut frame,
        )
        .unwrap();
        assert_eq!(selected, ControlFlow::Continue(true));
        assert_eq!(shared_positions.get(0).map(SourcePosition::value), Some(10));
        let rejected =
            SourceDocument::parse(br#"{"unknown":{"children":[false]},"\u0061":1}"#, &memory)
                .unwrap();
        assert_eq!(
            declared_positions_into(
                &rejected.bytes[rejected.span()],
                rejected.span().start,
                &names,
                &mut shared_positions,
                &mut frame,
            )
            .unwrap(),
            ControlFlow::Continue(false),
        );
        drop(frame);
        let omitted = SourceDocument::parse(br#"{"a":1,"c":3}"#, &memory).unwrap();
        assert!(matches!(
            declared_positions(&omitted, 0, &names).unwrap(),
            ControlFlow::Continue(None)
        ));
        let ControlFlow::Continue(Some(positions)) =
            ordered_positions(&omitted, 0, &names).unwrap()
        else {
            panic!("ordered omission did not report positions");
        };
        assert_eq!(
            std::array::from_fn(|slot| positions.get(slot).map(SourcePosition::value)),
            [Some(5), None, Some(11)]
        );
        for bytes in [
            br#"{"b":2,"a":1}"#.as_slice(),
            br#"{"a":1,"a":2}"#,
            br#"{"a":1,"unknown":3}"#,
        ] {
            let row = SourceDocument::parse(bytes, &memory).unwrap();
            assert!(matches!(
                ordered_positions(&row, 0, &names).unwrap(),
                ControlFlow::Continue(None)
            ));
        }
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn checked_member_scan_stops_at_the_first_typed_refusal() {
        let bounds = precision_resource_bounds::ResourceBounds::default();
        let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let armed = Cell::new(false);
        let calls = Cell::new(0);
        let result = precision_wire_model::with_typed_failure_scope(|earlier| {
            let check = || {
                if armed.get() {
                    calls.set(calls.get() + 1);
                    assert_eq!(earlier.capture(), Ok(true));
                    return Err(io::Error::from(io::ErrorKind::TimedOut));
                }
                Ok(())
            };
            let ControlFlow::Continue(document) =
                SourceDocument::parse_checked(br#"{"name":true}"#, &memory, &check).unwrap()
            else {
                panic!("initial source validation stopped")
            };
            armed.set(true);
            assert!(matches!(
                declared_positions(&document, 0, &["name"]),
                Ok(ControlFlow::Break(()))
            ));
            assert_eq!(calls.get(), 1);
            Err::<(), _>(io::Error::from(io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(result, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
            if source.kind() == io::ErrorKind::Interrupted)
        );
        assert_eq!(memory.retained_bytes(), 32);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
