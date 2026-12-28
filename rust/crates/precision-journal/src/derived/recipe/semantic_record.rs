use std::{
    convert::Infallible,
    error::Error,
    ops::{ControlFlow, Range},
};

use precision_binary_model::SHA256_HEX_CHARS;
use precision_claims::NamespaceId;
use precision_project_format::{
    CanonicalStoredMember, CanonicalStoredTail, CanonicalStoredTerminal, CanonicalStoredValue,
    CanonicalStoredValues, CompactStoredObject, CompactStoredSpan, EmissionError, EmissionMode,
    EmissionSink, HashSink, SourceError, StoredObjectModel, StoredResourceMembership,
    StoredValueSpan, WideStoredSpan, emit_scoped, open_stored_resource_map,
};
use precision_reproducibility::ProviderDescriptor;
use precision_resource_bounds::{
    MemoryReservation, ResourceAdmission, ResourceBound, ScopedMemory,
};
use precision_wire_model::ProjectionError;
use strum::{EnumCount, IntoEnumIterator};

use super::ResourceMembers;
use crate::DerivedError;
use crate::derived::constants::SEMANTIC_NAMESPACE_DOMAIN;
use crate::derived::storage::stored_row::{replay_source_failure, row_failure};
use crate::derived::storage::{
    STORED_HASH_CHECKPOINT_BYTES, stored_hash_checkpoint, stored_hash_checkpoint_reply_bytes,
    stored_hash_checkpoint_with,
};

const RECIPE_FIELDS: [&str; 9] = [
    "bounds",
    "decoder",
    "load_origin",
    "mapping",
    "metadata",
    "qualification",
    "request",
    "scope",
    "stage",
];
const REQUEST_FIELD: usize = 6;
type CompactProvider<'source> = CompactStoredObject<'source, ProviderDescriptor, 6>;
// The accepted request commits one quoted digest, including its delimiters.
type StoredInputLiteral = [u8; SHA256_HEX_CHARS + 2];

const TERMINAL_RECIPE_FIELDS: [usize; RECIPE_FIELDS.len()] = stored_ordinals(
    &RECIPE_FIELDS,
    &<super::DerivedRecipe as StoredObjectModel<11>>::MEMBERS,
);

const fn stored_ordinals<const N: usize>(expected: &[&str; N], stored: &[&str]) -> [usize; N] {
    let mut ordinals = [0; N];
    let mut fields = expected.as_slice();
    let mut slots = ordinals.as_mut_slice();
    while let (Some((field, remaining)), Some((slot, rest))) =
        (fields.split_first(), slots.split_first_mut())
    {
        *slot = stored_ordinal(field, stored) as usize;
        fields = remaining;
        slots = rest;
    }
    ordinals
}

#[expect(
    clippy::panic,
    reason = "a missing member makes a const recipe declaration invalid"
)]
const fn stored_ordinal(expected: &str, mut stored: &[&str]) -> u8 {
    let mut ordinal = 0_u8;
    while let Some((name, remaining)) = stored.split_first() {
        if same_field_name(expected.as_bytes(), name.as_bytes()) {
            return ordinal;
        }
        let Some(next) = ordinal.checked_add(1) else {
            panic!("the stored schema does not fit its compact ordinals");
        };
        ordinal = next;
        stored = remaining;
    }
    panic!("every semantic field has a stored ordinal");
}

const fn same_field_name(mut expected: &[u8], mut stored: &[u8]) -> bool {
    if expected.len() != stored.len() {
        return false;
    }
    while let (Some((&left, after_left)), Some((&right, after_right))) =
        (expected.split_first(), stored.split_first())
    {
        if left != right {
            return false;
        }
        expected = after_left;
        stored = after_right;
    }
    true
}

#[derive(Debug)]
pub(crate) struct StoredRecipeFacts {
    pub(crate) namespace: NamespaceId,
    pub(crate) bounds: ResourceMembers,
    pub(crate) range: Range<usize>,
}

type StoredNamespaceKey = [u8; SHA256_HEX_CHARS / 2];

pub(crate) struct VerifiedRecipeFacts<'key> {
    pub(crate) key: &'key StoredNamespaceKey,
    pub(crate) bounds: ResourceMembers,
    pub(crate) range: Range<usize>,
}

trait RecipeDelivery {
    type Facts;
    const CHECKS_KEY: bool = false;

    fn deliver(
        self,
        namespace: NamespaceId,
        bounds: ResourceMembers,
        range: Range<usize>,
    ) -> Result<Self::Facts, DerivedError>;
}

struct ReadRecipeFacts;

impl RecipeDelivery for ReadRecipeFacts {
    type Facts = StoredRecipeFacts;

    fn deliver(
        self,
        namespace: NamespaceId,
        bounds: ResourceMembers,
        range: Range<usize>,
    ) -> Result<Self::Facts, DerivedError> {
        Ok(StoredRecipeFacts {
            namespace,
            bounds,
            range,
        })
    }
}

struct CompareRecipeKey<'key, Verify> {
    key: &'key StoredNamespaceKey,
    verify: Verify,
}

impl<'key, Verify> RecipeDelivery for CompareRecipeKey<'key, Verify>
where
    Verify: FnOnce(&StoredNamespaceKey, NamespaceId) -> Result<(), DerivedError>,
{
    type Facts = VerifiedRecipeFacts<'key>;
    const CHECKS_KEY: bool = true;

    fn deliver(
        self,
        namespace: NamespaceId,
        bounds: ResourceMembers,
        range: Range<usize>,
    ) -> Result<Self::Facts, DerivedError> {
        (self.verify)(self.key, namespace)?;
        Ok(VerifiedRecipeFacts {
            key: self.key,
            bounds,
            range,
        })
    }
}

type ReservedRecipeFacts<'memory, 'resources, A, Facts = StoredRecipeFacts> =
    (Facts, MemoryReservation<'memory, 'resources, A>);

#[derive(Debug)]
enum RecipeEmissionFailure<Admission: Error + 'static> {
    Admission(Admission),
    Projection(ProjectionError),
    Replay(SourceError<Admission, Infallible>),
    MissingMember(&'static str),
    Emission(EmissionError),
}

impl<Admission: Error + Send + Sync + Into<DerivedError> + 'static>
    From<RecipeEmissionFailure<Admission>> for DerivedError
{
    fn from(failure: RecipeEmissionFailure<Admission>) -> Self {
        match failure {
            RecipeEmissionFailure::Admission(source) => source.into(),
            RecipeEmissionFailure::Projection(source) => source.into(),
            RecipeEmissionFailure::Replay(source) => replay_source_failure(source),
            RecipeEmissionFailure::MissingMember(name) => missing(name),
            RecipeEmissionFailure::Emission(source) => row_failure(source),
        }
    }
}

type RecipeEmission<Admission> = Result<ControlFlow<()>, RecipeEmissionFailure<Admission>>;
type RecipeHashReply<Admission> =
    Result<ControlFlow<(), NamespaceId>, RecipeEmissionFailure<Admission>>;

trait RecipeReply {
    const HASH: bool;
    const SELECTOR: bool;
}

struct RecipeSlots<const HASH: bool, const SELECTOR: bool>;

impl<const HASH: bool, const SELECTOR: bool> RecipeReply for RecipeSlots<HASH, SELECTOR> {
    const HASH: bool = HASH;
    const SELECTOR: bool = SELECTOR;
}

type ReservedRecipeReply = RecipeSlots<true, true>;
type ProvedRecipeReply = RecipeSlots<true, false>;
#[cfg(test)]
type UnreservedRecipeReply = RecipeSlots<false, false>;

trait RecipeSink: EmissionSink {
    type WriteError;

    const PRESERVES_SOURCE_POLICY: bool = false;

    fn write_chunk(&mut self, bytes: &[u8]) -> Result<(), Self::WriteError>;
    fn emission_failure(error: Self::WriteError) -> EmissionError;
}

impl RecipeSink for HashSink {
    type WriteError = Infallible;

    const PRESERVES_SOURCE_POLICY: bool = true;

    fn write_chunk(&mut self, bytes: &[u8]) -> Result<(), Self::WriteError> {
        self.update(bytes);
        Ok(())
    }

    fn emission_failure(error: Self::WriteError) -> EmissionError {
        match error {}
    }
}

trait RecipeMembers<'source, 'memory, 'resources, A: ResourceAdmission + ?Sized> {
    type BoundsSelection: Copy;

    const VIEW_BYTES: usize;
    const REQUEST_INPUT_BYTES: usize = size_of::<&[u8]>();
    const REPLAY_DOCUMENT_BYTES: usize = 0;
    const TERMINAL_INPUT_BYTES: usize = 0;
    const PROVED_FIELD_WORKSPACE: Option<usize> = None;
    const INPUT_COORDINATE_BYTES: Option<usize> = None;

    fn field_bytes(&self, index: usize) -> Option<&'source [u8]>;
    fn select_bounds(&self) -> Option<Self::BoundsSelection>;
    fn bounds_bytes(&self, selected: Self::BoundsSelection) -> Option<&'source [u8]>;

    fn input_coordinate(&self, _input: &'source StoredInputLiteral) -> Option<u16> {
        None
    }
    fn input_at(&self, _start: u16) -> Option<&'source StoredInputLiteral> {
        None
    }

    fn field_workspace(&self) -> usize {
        size_of::<CanonicalStoredValue<'_, '_, '_, '_, A>>() + size_of::<Option<&[u8]>>()
    }

    fn field_selection_after_input(&self) -> GroupSelection {
        Self::PROVED_FIELD_WORKSPACE.map_or_else(
            || GroupSelection::Replay(self.field_workspace()),
            GroupSelection::ProvedAfterInput,
        )
    }

    fn terminal_request_input(
        &self,
        _: &MemoryReservation<'_, 'resources, A>,
        _: u64,
    ) -> Option<&'source [u8]> {
        None
    }
    fn proved_provider(&self, _: usize) -> Option<CompactProvider<'source>> {
        None
    }
    fn with_field<T>(
        &self,
        index: usize,
        operation: impl FnOnce(CanonicalStoredValue<'_, 'source, 'memory, 'resources, A>) -> T,
    ) -> Option<T>;
    fn object_range(&self) -> Range<usize>;
}

impl<'source, 'memory, 'resources, A, S> RecipeMembers<'source, 'memory, 'resources, A>
    for CanonicalStoredValues<
        '_,
        'source,
        'memory,
        'resources,
        A,
        { RECIPE_FIELDS.len() },
        Infallible,
        S,
    >
where
    A: ResourceAdmission + ?Sized,
    S: StoredValueSpan,
{
    type BoundsSelection = &'source [u8];
    const VIEW_BYTES: usize = 0;

    fn field_bytes(&self, index: usize) -> Option<&'source [u8]> {
        self.get(index).map(|value| value.bytes())
    }

    fn select_bounds(&self) -> Option<Self::BoundsSelection> {
        self.field_bytes(0)
    }

    fn bounds_bytes(&self, selected: Self::BoundsSelection) -> Option<&'source [u8]> {
        Some(selected)
    }

    fn with_field<T>(
        &self,
        index: usize,
        operation: impl FnOnce(CanonicalStoredValue<'_, 'source, 'memory, 'resources, A>) -> T,
    ) -> Option<T> {
        self.get(index).map(operation)
    }

    fn object_range(&self) -> Range<usize> {
        self.object_range()
    }
}

impl<'source, 'memory, 'resources, A, Root> RecipeMembers<'source, 'memory, 'resources, A>
    for CanonicalStoredTail<'_, 'source, 'memory, 'resources, A, Root, 10>
where
    A: ResourceAdmission + ?Sized,
    Root: StoredObjectModel<10>,
{
    type BoundsSelection = &'source [u8];
    const VIEW_BYTES: usize = size_of::<Option<Self>>();
    const REQUEST_INPUT_BYTES: usize =
        CanonicalStoredValue::<'_, 'source, 'memory, 'resources, A>::REQUEST_INPUT_LITERAL_BYTES;

    fn field_bytes(&self, index: usize) -> Option<&'source [u8]> {
        self.get(RECIPE_FIELDS.get(index)?)
            .map(|value| value.bytes())
    }

    fn select_bounds(&self) -> Option<Self::BoundsSelection> {
        self.field_bytes(0)
    }

    fn bounds_bytes(&self, selected: Self::BoundsSelection) -> Option<&'source [u8]> {
        Some(selected)
    }

    fn field_workspace(&self) -> usize {
        let selecting = size_of::<(
            &Self,
            usize,
            &str,
            Range<usize>,
            &[&str],
            std::slice::Iter<'_, &str>,
        )>() + size_of::<Option<usize>>();
        let selected = size_of::<Option<CanonicalStoredValue<'_, '_, '_, '_, A>>>()
            + size_of::<Option<&[u8]>>();
        selecting.max(selected)
    }

    fn with_field<T>(
        &self,
        index: usize,
        operation: impl FnOnce(CanonicalStoredValue<'_, 'source, 'memory, 'resources, A>) -> T,
    ) -> Option<T> {
        self.get(RECIPE_FIELDS.get(index)?).map(operation)
    }

    fn object_range(&self) -> Range<usize> {
        self.object_range()
    }
}

impl<'source, 'memory, 'resources, A, Root, const FOLLOWING: usize>
    RecipeMembers<'source, 'memory, 'resources, A>
    for &CanonicalStoredTerminal<'source, 'memory, 'resources, A, Root, 10, FOLLOWING>
where
    A: ResourceAdmission + ?Sized,
    Root: StoredObjectModel<10>,
{
    type BoundsSelection = CompactStoredSpan;
    const VIEW_BYTES: usize = size_of::<Self>();
    const REQUEST_INPUT_BYTES: usize =
        CanonicalStoredValue::<'_, 'source, 'memory, 'resources, A>::REQUEST_INPUT_LITERAL_BYTES;
    const REPLAY_DOCUMENT_BYTES: usize = CanonicalStoredTerminal::<
        'source,
        'memory,
        'resources,
        A,
        Root,
        10,
        FOLLOWING,
    >::REPLAY_DOCUMENT_BYTES;
    const TERMINAL_INPUT_BYTES: usize = CanonicalStoredTerminal::<
        'source,
        'memory,
        'resources,
        A,
        Root,
        10,
        FOLLOWING,
    >::REQUEST_INPUT_LITERAL_BYTES;
    const PROVED_FIELD_WORKSPACE: Option<usize> = Some(
        CanonicalStoredTerminal::<'source, 'memory, 'resources, A, Root, 10, FOLLOWING>::FIELD_BYTES_WORKSPACE,
    );
    const INPUT_COORDINATE_BYTES: Option<usize> = Some(size_of::<(
        &Self,
        &[u8],
        &StoredInputLiteral,
        Option<&StoredInputLiteral>,
        Range<usize>,
        usize,
    )>());

    fn field_bytes(&self, index: usize) -> Option<&'source [u8]> {
        let stored = *TERMINAL_RECIPE_FIELDS.get(index)?;
        CanonicalStoredTerminal::field_bytes_at(self, stored, RECIPE_FIELDS.get(index)?)
    }

    fn select_bounds(&self) -> Option<Self::BoundsSelection> {
        self.field_span_at(TERMINAL_RECIPE_FIELDS[0], RECIPE_FIELDS[0])
    }

    fn bounds_bytes(&self, selected: Self::BoundsSelection) -> Option<&'source [u8]> {
        let (start, end) = selected.bounds();
        self.identity_bytes().get(start..end)
    }

    fn input_coordinate(&self, input: &'source StoredInputLiteral) -> Option<u16> {
        let start = input
            .as_ptr()
            .addr()
            .checked_sub(self.identity_bytes().as_ptr().addr())?;
        let start = u16::try_from(start).ok()?;
        self.input_at(start)
            .filter(|same| std::ptr::eq(*same, input))
            .map(|_| start)
    }

    fn input_at(&self, start: u16) -> Option<&'source StoredInputLiteral> {
        let start = usize::from(start);
        let end = start.checked_add(size_of::<StoredInputLiteral>())?;
        self.identity_bytes().get(start..end)?.try_into().ok()
    }

    fn field_workspace(&self) -> usize {
        CanonicalStoredTerminal::<'source, 'memory, 'resources, A, Root, 10, FOLLOWING>::FIELD_BYTES_WORKSPACE
    }

    fn terminal_request_input(
        &self,
        phase: &MemoryReservation<'_, 'resources, A>,
        vacant_reply: u64,
    ) -> Option<&'source [u8]> {
        CanonicalStoredTerminal::request_input_literal(
            self,
            TERMINAL_RECIPE_FIELDS[REQUEST_FIELD],
            phase,
            vacant_reply,
        )
    }

    fn proved_provider(&self, index: usize) -> Option<CompactProvider<'source>> {
        let stored = *TERMINAL_RECIPE_FIELDS.get(index)?;
        self.nested_object_at::<ProviderDescriptor, 6>(stored, RECIPE_FIELDS.get(index)?)
    }

    fn with_field<T>(
        &self,
        index: usize,
        operation: impl FnOnce(CanonicalStoredValue<'_, 'source, 'memory, 'resources, A>) -> T,
    ) -> Option<T> {
        CanonicalStoredTerminal::with_field(self, RECIPE_FIELDS.get(index)?, operation)
    }

    fn object_range(&self) -> Range<usize> {
        CanonicalStoredTerminal::object_range(self)
    }
}

/// Derives semantic identity from complete values of an already canonical production recipe.
///
/// # Errors
/// Original checkpoint, admission, projection or emission refusal.
pub(crate) fn namespace_from_record<'memory, 'resources, A>(
    memory: &'memory ScopedMemory<'resources, A>,
    recipe: Option<CanonicalStoredMember<'_, '_, 'memory, 'resources, A>>,
    collect_bounds: bool,
    pending_reply: u64,
) -> Result<ControlFlow<(), ReservedRecipeFacts<'memory, 'resources, A>>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let Some(recipe) = recipe else {
        if stored_hash_checkpoint(memory)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        return Err(missing("recipe"));
    };
    if recipe.supports_compact_value_spans() {
        read_recipe::<A, CompactStoredSpan>(recipe, collect_bounds, pending_reply)
    } else {
        read_recipe::<A, WideStoredSpan>(recipe, collect_bounds, pending_reply)
    }
}

/// Derives the same semantic identity from the admitted original terminal proof.
pub(crate) fn namespace_from_observed_record<
    'row,
    'source: 'row,
    'memory: 'row,
    'resources: 'memory,
    A,
    Root,
>(
    memory: &'memory ScopedMemory<'resources, A>,
    reopen: impl FnOnce()
        -> Option<CanonicalStoredTail<'row, 'source, 'memory, 'resources, A, Root, 10>>,
    collect_bounds: bool,
    pending_reply: u64,
) -> Result<ControlFlow<(), ReservedRecipeFacts<'memory, 'resources, A>>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Root: StoredObjectModel<10>,
{
    finish_recipe::<A, CompactStoredSpan, _, _>(
        memory,
        reopen,
        (collect_bounds, pending_reply, ReadRecipeFacts),
    )
}

/// Verifies a bound recipe against its original key before returning its other facts.
pub(crate) fn verify_bound_recipe<'key, 'memory, 'resources, A, Root, const FOLLOWING: usize>(
    recipe: &CanonicalStoredTerminal<'_, 'memory, 'resources, A, Root, 10, FOLLOWING>,
    key: &'key StoredNamespaceKey,
    collect_bounds: bool,
    pending_reply: u64,
    verify: impl FnOnce(&StoredNamespaceKey, NamespaceId) -> Result<(), DerivedError>,
) -> Result<
    ControlFlow<(), ReservedRecipeFacts<'memory, 'resources, A, VerifiedRecipeFacts<'key>>>,
    DerivedError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    Root: StoredObjectModel<10>,
{
    finish_recipe::<A, CompactStoredSpan, _, _>(
        recipe.memory(),
        || Some(recipe),
        (
            collect_bounds,
            pending_reply,
            CompareRecipeKey { key, verify },
        ),
    )
}

fn read_recipe<'memory, 'resources, A, S: StoredValueSpan>(
    recipe: CanonicalStoredMember<'_, '_, 'memory, 'resources, A>,
    collect_bounds: bool,
    pending_reply: u64,
) -> Result<ControlFlow<(), ReservedRecipeFacts<'memory, 'resources, A>>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let memory = recipe.memory();
    if stored_hash_checkpoint(memory)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let raw_failure = size_of::<
        Result<ControlFlow<()>, precision_project_format::SourceError<A::Error, Infallible>>,
    >();
    let reply = size_of::<Result<ControlFlow<()>, DerivedError>>();
    let bytes = precision_wire_model::checked_workspace_size(
        0,
        &[
            size_of::<CanonicalStoredMember<'_, '_, '_, '_, A>>()
                .max(raw_failure)
                .max(reply),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let available_reply = if memory.admission().live_memory_admission_is_passive() {
        pending_reply
    } else {
        0
    };
    let ControlFlow::Continue(preflight) =
        admit_frame(memory, bytes.saturating_sub(available_reply))?
    else {
        return Ok(ControlFlow::Break(()));
    };
    // The locator has been consumed when the selector's failure is mapped.
    // The successful selection carries its own grant into emission.
    let ControlFlow::Continue(recipe) = recipe
        .members_with_spans::<{ RECIPE_FIELDS.len() }, S>(&RECIPE_FIELDS)
        .map_err(replay_source_failure)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let recipe = recipe.ok_or_else(|| missing("recipe"))?;
    drop(preflight);
    finish_recipe::<A, S, _, _>(
        memory,
        || Some(recipe),
        (collect_bounds, available_reply, ReadRecipeFacts),
    )
}

type RecipeInputReply<'source, 'memory, 'resources, A, Fields> = Result<
    ControlFlow<
        (),
        (
            Fields,
            &'source StoredInputLiteral,
            MemoryReservation<'memory, 'resources, A>,
        ),
    >,
    DerivedError,
>;

fn open_recipe_input<'source, 'memory, 'resources, A, S, Fields>(
    memory: &'memory ScopedMemory<'resources, A>,
    reopen: impl FnOnce() -> Option<Fields>,
    pending_reply: u64,
) -> RecipeInputReply<'source, 'memory, 'resources, A, Fields>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    S: StoredValueSpan,
    Fields: RecipeMembers<'source, 'memory, 'resources, A>,
{
    // The field reply can be initialized before its temporary document drops.
    // The ordinary view already obtained its document from the caller.
    let replay = if Fields::REPLAY_DOCUMENT_BYTES == 0 {
        0
    } else {
        precision_wire_model::checked_workspace_size(
            Fields::REPLAY_DOCUMENT_BYTES as u64,
            &[size_of::<
                Option<Result<ControlFlow<(), &[u8]>, DerivedError>>,
            >()],
        )
        .map_err(DerivedError::from)?
        .saturating_sub(pending_reply)
    };
    let input_bytes = precision_wire_model::checked_workspace_size(
        replay,
        &[
            Fields::VIEW_BYTES,
            size_of::<CanonicalStoredValue<'_, '_, '_, '_, A>>(),
            Fields::REQUEST_INPUT_BYTES,
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let can_read_terminal_literal =
        Fields::TERMINAL_INPUT_BYTES != 0 && memory.admission().local_source_checkpoint_is_inert();
    let literal_bytes = precision_wire_model::checked_workspace_size(
        Fields::TERMINAL_INPUT_BYTES as u64,
        &[
            Fields::VIEW_BYTES,
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let retained_literal = (Fields::VIEW_BYTES
        + size_of::<&StoredInputLiteral>()
        + size_of::<MemoryReservation<'_, '_, A>>()) as u64;
    let borrowed_literal =
        if can_read_terminal_literal && memory.admission().live_memory_admission_is_passive() {
            // The vacant production reply admits the count and the literal
            // comparison. The selected input and its guard have their own debit.
            pending_reply
                .saturating_sub(size_of::<u64>() as u64)
                .min(Fields::TERMINAL_INPUT_BYTES as u64)
        } else {
            0
        };
    let first_bytes = if can_read_terminal_literal {
        literal_bytes
            .saturating_sub(borrowed_literal)
            .max(retained_literal)
            .min(input_bytes)
    } else {
        input_bytes
    };
    let ControlFlow::Continue(mut frame) = admit_frame(memory, first_bytes)? else {
        return Ok(ControlFlow::Break(()));
    };
    let recipe = reopen().ok_or(DerivedError::UnreportedSourceInspection)?;
    let literal: Option<&StoredInputLiteral> = if can_read_terminal_literal {
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        recipe
            .terminal_request_input(&frame, borrowed_literal)
            .and_then(|bytes| bytes.try_into().ok())
    } else {
        None
    };
    let input = if let Some(input) = literal {
        let released = frame.shrink(first_bytes.saturating_sub(retained_literal));
        debug_assert!(released);
        input
    } else {
        if input_bytes > first_bytes {
            let admitted = frame.grow(input_bytes - first_bytes);
            if precision_wire_model::projection_checkpoint()
                .map_err(DerivedError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            admitted.map_err(Into::<DerivedError>::into)?;
        }
        let ControlFlow::Continue(input) = recipe_input::<A, S, _>(&recipe, &mut frame)? else {
            return Ok(ControlFlow::Break(()));
        };
        let completed = replay + (size_of::<&[u8]>() - size_of::<&StoredInputLiteral>()) as u64;
        let released = frame.shrink(completed);
        debug_assert!(released);
        input
    };
    Ok(ControlFlow::Continue((recipe, input, frame)))
}

fn finish_recipe<'source, 'memory, 'resources, A, S, Fields, Delivery>(
    memory: &'memory ScopedMemory<'resources, A>,
    reopen: impl FnOnce() -> Option<Fields>,
    (collect_bounds, pending_reply, delivery): (bool, u64, Delivery),
) -> Result<
    ControlFlow<(), ReservedRecipeFacts<'memory, 'resources, A, Delivery::Facts>>,
    DerivedError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    S: StoredValueSpan,
    Delivery: RecipeDelivery,
    Fields: RecipeMembers<'source, 'memory, 'resources, A>,
{
    let ControlFlow::Continue((recipe, input, mut frame)) =
        open_recipe_input::<A, S, Fields>(memory, reopen, pending_reply)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let coordinate_reply = size_of::<CanonicalStoredValue<'_, '_, '_, '_, A>>()
        + size_of::<RecipeHashReply<A::Error>>();
    // Both reply slots are vacant before hashing. The compact view can
    // deliver the input later from the same checked physical bytes.
    if let Some(workspace) = Fields::INPUT_COORDINATE_BYTES
        && workspace <= coordinate_reply
        && (workspace + size_of::<usize>()) as u64 <= pending_reply
        && memory.admission().live_memory_admission_is_passive()
        && memory.admission().local_source_checkpoint_is_inert()
        && let Some(coordinate) = recipe.input_coordinate(input)
    {
        let released = frame.shrink((size_of::<&StoredInputLiteral>() - size_of::<u16>()) as u64);
        debug_assert!(released);
        return finish_recipe_input::<A, S, Fields, Delivery>(
            memory,
            recipe,
            frame,
            move |recipe| recipe.input_at(coordinate),
            (collect_bounds, pending_reply, delivery),
        );
    }
    finish_recipe_input::<A, S, Fields, Delivery>(
        memory,
        recipe,
        frame,
        move |_| Some(input),
        (collect_bounds, pending_reply, delivery),
    )
}

fn finish_recipe_input<'source, 'memory, 'resources, A, S, Fields, Delivery>(
    memory: &'memory ScopedMemory<'resources, A>,
    recipe: Fields,
    frame: MemoryReservation<'memory, 'resources, A>,
    input: impl FnOnce(&Fields) -> Option<&'source StoredInputLiteral>,
    delivery: (bool, u64, Delivery),
) -> Result<
    ControlFlow<(), ReservedRecipeFacts<'memory, 'resources, A, Delivery::Facts>>,
    DerivedError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    S: StoredValueSpan,
    Delivery: RecipeDelivery,
    Fields: RecipeMembers<'source, 'memory, 'resources, A>,
{
    let (collect_bounds, pending_reply, consumer) = delivery;
    if Delivery::CHECKS_KEY
        && Fields::PROVED_FIELD_WORKSPACE.is_some()
        && memory.admission().live_memory_admission_is_passive()
        && memory.admission().local_source_checkpoint_is_inert()
        && recipe.field_workspace().max(size_of::<Option<&[u8]>>()) as u64 <= pending_reply
        && size_of::<Option<Fields::BoundsSelection>>() <= size_of::<RecipeHashReply<A::Error>>()
    {
        // The vacant production reply covers selection before building the hash.
        // The selected coordinates then occupy part of the future hash reply.
        let bounds = recipe.select_bounds();
        return finish_recipe_input_in::<A, S, Fields, Delivery, ProvedRecipeReply>(
            memory,
            recipe,
            frame,
            input,
            (collect_bounds, pending_reply, consumer, bounds),
        );
    }
    finish_recipe_input_in::<A, S, Fields, Delivery, ReservedRecipeReply>(
        memory,
        recipe,
        frame,
        input,
        (collect_bounds, pending_reply, consumer, None),
    )
}

fn finish_recipe_input_in<'source, 'memory, 'resources, A, S, Fields, Delivery, Reply>(
    memory: &'memory ScopedMemory<'resources, A>,
    recipe: Fields,
    mut frame: MemoryReservation<'memory, 'resources, A>,
    input: impl FnOnce(&Fields) -> Option<&'source StoredInputLiteral>,
    (collect_bounds, pending_reply, delivery, bounds): (
        bool,
        u64,
        Delivery,
        Option<Fields::BoundsSelection>,
    ),
) -> Result<
    ControlFlow<(), ReservedRecipeFacts<'memory, 'resources, A, Delivery::Facts>>,
    DerivedError,
>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    S: StoredValueSpan,
    Delivery: RecipeDelivery,
    Reply: RecipeReply,
    Fields: RecipeMembers<'source, 'memory, 'resources, A>,
{
    let emission_bytes = precision_wire_model::checked_workspace_size(
        Fields::VIEW_BYTES as u64,
        &[
            size_of::<HashSink>(),
            size_of_val(&input),
            proved_selection_credit::<A, Reply>(),
            size_of::<RecipeHashReply<A::Error>>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let result_bytes =
        recipe_fact_reply_bytes::<A, Delivery::Facts>(Fields::VIEW_BYTES, pending_reply)
            .map_err(DerivedError::from)?;
    let emission_bytes = emission_bytes.saturating_sub(pending_reply);
    let retained = frame.retained_bytes();
    let peak = emission_bytes.max(result_bytes).max(retained);
    let admitted = frame.grow(peak - retained);
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    admitted.map_err(Into::<DerivedError>::into)?;
    if stored_hash_checkpoint(memory)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let emitted: RecipeHashReply<A::Error> = {
        let mut hash = HashSink::new();
        match emit_recipe::<A, S, _, _, Reply, _>(memory, &recipe, (input, bounds), &mut hash) {
            Ok(ControlFlow::Continue(())) => {
                Ok(ControlFlow::Continue(NamespaceId::new(hash.finish())))
            }
            Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
            Err(source) => Err(source),
        }
    };
    // Expand the original typed cause after the digest state is gone.
    let ControlFlow::Continue(namespace) = emitted? else {
        return Ok(ControlFlow::Break(()));
    };
    // The completed hash context can hold a membership-only scan of the
    // terminal's original bounds while the recipe-facts result is vacant.
    let compact_bounds = if collect_bounds
        && let Some(field_workspace) = Fields::PROVED_FIELD_WORKSPACE
        && memory.admission().local_source_checkpoint_is_inert()
        && memory.admission().shares_live_and_source_admission()
    {
        proved_membership_bytes::<A>(Fields::VIEW_BYTES, field_workspace, pending_reply)
            .map_err(DerivedError::from)?
    } else {
        0
    };
    let retained = result_bytes.max(compact_bounds).min(peak);
    let released = frame.shrink(peak - retained);
    debug_assert!(released);
    if stored_hash_checkpoint(memory)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    // The hash has retired. Grow only the difference to the smaller
    // membership phase and use the existing guard on the same ledger.
    if compact_bounds > retained {
        let admitted = frame.grow(compact_bounds - retained);
        if precision_wire_model::projection_checkpoint()
            .map_err(DerivedError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        admitted.map_err(Into::<DerivedError>::into)?;
    }
    let bounds = if collect_bounds {
        let ControlFlow::Continue(bounds) = collect_recipe_bounds::<A, S, Fields>(
            memory,
            &recipe,
            &mut frame,
            compact_bounds != 0,
            result_bytes,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        bounds
    } else {
        ResourceMembers::default()
    };
    let range = recipe.object_range();
    if stored_hash_checkpoint(memory)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    drop(recipe);
    let facts = delivery.deliver(namespace, bounds, range)?;
    let transfer = size_of::<ReservedRecipeFacts<'_, '_, A, Delivery::Facts>>() as u64;
    let released = frame.shrink(result_bytes - transfer);
    debug_assert!(released);
    Ok(ControlFlow::Continue((facts, frame)))
}

fn collect_recipe_bounds<'source, 'memory, 'resources: 'memory, A, S, Fields>(
    memory: &ScopedMemory<'_, A>,
    recipe: &Fields,
    frame: &mut MemoryReservation<'_, '_, A>,
    read_membership: bool,
    result_bytes: u64,
) -> Result<ControlFlow<(), ResourceMembers>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized + 'resources,
    S: StoredValueSpan,
    Fields: RecipeMembers<'source, 'memory, 'resources, A>,
{
    let bounds = recipe.field_bytes(0).ok_or_else(|| missing("bounds"))?;
    let occupied = (Fields::VIEW_BYTES
        + size_of::<NamespaceId>()
        + size_of::<MemoryReservation<'_, '_, A>>()
        + size_of::<(&[u8], u64, bool, bool)>()) as u64;
    let vacant = frame.retained_bytes().saturating_sub(occupied);
    let read_checkpointed = Fields::PROVED_FIELD_WORKSPACE.is_some()
        && memory.admission().shares_live_and_source_admission()
        && !memory.admission().local_source_checkpoint_is_inert()
        && vacant >= StoredResourceMembership::checkpoint_workspace::<A>() as u64;
    let selected = if read_membership {
        StoredResourceMembership::read(bounds, frame)
    } else if read_checkpointed {
        StoredResourceMembership::read_checkpointed(bounds, frame, vacant)
    } else {
        Ok(ControlFlow::Continue(None))
    };
    let ControlFlow::Continue(selected) = selected.map_err(replay_source_failure)? else {
        return Ok(ControlFlow::Break(()));
    };
    if read_membership {
        let released = frame.shrink(frame.retained_bytes() - result_bytes);
        debug_assert!(released);
    }
    if let Some(membership) = selected {
        return Ok(ControlFlow::Continue(membership.bounds().collect()));
    }
    bound_members::<A, S, _>(memory, recipe, bounds, read_membership || read_checkpointed)
}

fn proved_membership_bytes<A: ResourceAdmission + ?Sized>(
    view_bytes: usize,
    field_workspace: usize,
    pending_reply: u64,
) -> Result<u64, ProjectionError> {
    let workspace = StoredResourceMembership::workspace::<A>();
    let reading = size_of::<&[u8]>() + workspace;
    let bytes = precision_wire_model::checked_workspace_size(
        view_bytes as u64,
        &[
            size_of::<NamespaceId>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
            size_of::<(u64, bool)>(),
            field_workspace.max(reading),
        ],
    )?;
    // The production reply remains empty while the membership is read.
    Ok(bytes.saturating_sub(pending_reply).max(workspace as u64))
}

fn recipe_fact_reply_bytes<A: ResourceAdmission + ?Sized, Facts>(
    view_bytes: usize,
    pending_reply: u64,
) -> Result<u64, ProjectionError> {
    let reply = precision_wire_model::checked_workspace_size(
        view_bytes as u64,
        &[
            size_of::<NamespaceId>(),
            size_of::<Result<ControlFlow<(), ReservedRecipeFacts<'_, '_, A, Facts>>, DerivedError>>(
            ),
            size_of::<CanonicalStoredValue<'_, '_, '_, '_, A>>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )?;
    // The source lends its vacant reply until the facts take their own guard.
    Ok(reply
        .saturating_sub(pending_reply)
        .max(size_of::<ReservedRecipeFacts<'_, '_, A, Facts>>() as u64))
}

fn recipe_input<'source, 'memory, 'resources: 'memory, A, S, Fields>(
    recipe: &Fields,
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> Result<ControlFlow<(), &'source StoredInputLiteral>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized + 'resources,
    S: StoredValueSpan,
    Fields: RecipeMembers<'source, 'memory, 'resources, A>,
{
    if precision_wire_model::projection_checkpoint()
        .map_err(DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    recipe
        .with_field(REQUEST_FIELD, |request| {
            request_input_field::<A, S, Fields>(&request, frame)
        })
        .ok_or_else(|| missing("request"))?
}

fn request_input_field<'source, 'memory, 'resources: 'memory, A, S, Fields>(
    request: &CanonicalStoredValue<'_, 'source, 'memory, 'resources, A>,
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> Result<ControlFlow<(), &'source StoredInputLiteral>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized + 'resources,
    S: StoredValueSpan,
    Fields: RecipeMembers<'source, 'memory, 'resources, A>,
{
    let extra = (Fields::REQUEST_INPUT_BYTES - size_of::<&[u8]>()) as u64;
    if extra != 0 {
        let literal = request
            .request_input_literal(frame)
            .and_then(|bytes| bytes.try_into().ok());
        // Keep only the original input word available for the ordinary
        // selector or the borrowed result once the literal attempt ends.
        let released = frame.shrink(extra);
        debug_assert!(released);
        if let Some(input) = literal {
            return Ok(ControlFlow::Continue(input));
        }
    }
    let ControlFlow::Continue(request_members) = request
        .members_with_spans::<1, S>(&["input"])
        .map_err(replay_source_failure)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let request_members = request_members.ok_or_else(|| missing("request.input"))?;
    let input = required(&request_members, 0, "request.input")?
        .bytes()
        .try_into()
        .map_err(|_| missing("request.input"))?;
    Ok(ControlFlow::Continue(input))
}

fn emit_recipe<
    'source,
    'memory,
    'resources: 'memory,
    A,
    S,
    Sink,
    Fields,
    Reply: RecipeReply,
    Input,
>(
    memory: &ScopedMemory<'_, A>,
    recipe: &Fields,
    (input, preselected_bounds): (Input, Option<Fields::BoundsSelection>),
    sink: &mut Sink,
) -> RecipeEmission<A::Error>
where
    A: ResourceAdmission + ?Sized + 'resources,
    S: StoredValueSpan,
    Sink: RecipeSink,
    Input: FnOnce(&Fields) -> Option<&'source StoredInputLiteral>,
    Fields: RecipeMembers<'source, 'memory, 'resources, A>,
{
    use RecipePart::{Literal, Member};
    let ControlFlow::Continue(passive_source) =
        emit_recipe_bounds::<A, Sink, Fields, Reply>(memory, recipe, preselected_bounds, sink)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    if emit_provider::<A, S, _, _, Reply>(memory, sink, recipe, 1)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let input = input(recipe).ok_or(RecipeEmissionFailure::MissingMember("request.input"))?;
    // The checked request input moves directly into its one-member group.
    let input_written = if passive_source {
        write_preselected_member::<A, _, Reply, PRESELECTED_INPUT>(memory, sink, input.as_slice())
    } else {
        write_member_group::<A, _, Reply, ()>(
            memory,
            sink,
            |_| Some(input.as_slice()),
            || {
                &[
                    Literal(b",\"input\":"),
                    Member(0, "request.input"),
                    Literal(b",\"load_origin\":"),
                ]
            },
            GroupSelection::Borrowed,
            0,
        )
    };
    if input_written?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if emit_provider::<A, S, _, _, Reply>(memory, sink, recipe, 2)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if write_member_group::<A, _, Reply, Input>(
        memory,
        sink,
        |index| recipe.field_bytes(index),
        || {
            &[
                Literal(b",\"mapping\":"),
                Member(3, "mapping"),
                Literal(b",\"metadata\":"),
            ]
        },
        recipe.field_selection_after_input(),
        0,
    )?
    .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    if emit_provider::<A, S, _, _, Reply>(memory, sink, recipe, 4)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    write_member_group::<A, _, Reply, Input>(
        memory,
        sink,
        |index| recipe.field_bytes(index),
        || {
            &[
                Literal(b",\"qualification\":"),
                Member(5, "qualification"),
                Literal(b",\"request\":"),
                Member(6, "request"),
                Literal(b",\"scope\":"),
                Member(7, "scope"),
                Literal(b",\"stage\":"),
                Member(8, "stage"),
                Literal(b"}]"),
            ]
        },
        recipe.field_selection_after_input(),
        0,
    )
}

fn emit_recipe_bounds<'source, 'memory, 'resources: 'memory, A, Sink, Fields, Reply: RecipeReply>(
    memory: &ScopedMemory<'_, A>,
    recipe: &Fields,
    preselected_bounds: Option<Fields::BoundsSelection>,
    sink: &mut Sink,
) -> Result<ControlFlow<(), bool>, RecipeEmissionFailure<A::Error>>
where
    A: ResourceAdmission + ?Sized + 'resources,
    Sink: RecipeSink,
    Fields: RecipeMembers<'source, 'memory, 'resources, A>,
{
    use RecipePart::{Literal, Member};
    let prepared = if Reply::HASH {
        size_of::<RecipeHashReply<A::Error>>() + proved_selection_credit::<A, Reply>()
    } else {
        0
    };
    let selection = recipe.field_workspace().max(size_of::<Option<&[u8]>>());
    // Select before building the optional guard. The admitted reply can
    // cover the whole lookup when only its selected bounds survive.
    let (bounds, preflight) = if Reply::HASH && !Reply::SELECTOR {
        (
            preselected_bounds.ok_or(RecipeEmissionFailure::MissingMember("bounds"))?,
            None,
        )
    } else if selection <= prepared {
        let bounds = recipe
            .select_bounds()
            .ok_or(RecipeEmissionFailure::MissingMember("bounds"))?;
        (bounds, None)
    } else {
        let bytes = precision_wire_model::checked_workspace_size(
            (selection - prepared) as u64,
            &[size_of::<Option<MemoryReservation<'_, '_, A>>>()],
        )
        .map_err(RecipeEmissionFailure::Projection)?;
        let ControlFlow::Continue(mut frame) = admit_frame(memory, bytes)? else {
            return Ok(ControlFlow::Break(()));
        };
        let bounds = recipe
            .select_bounds()
            .ok_or(RecipeEmissionFailure::MissingMember("bounds"))?;
        if Reply::HASH {
            drop(frame);
            (bounds, None)
        } else {
            // The fallible oracle has no enclosing selection slot for the slice.
            let carry =
                (size_of::<Option<MemoryReservation<'_, '_, A>>>() + size_of::<&[u8]>()) as u64;
            let retired = frame.shrink(frame.retained_bytes() - carry);
            debug_assert!(retired);
            (bounds, Some(frame))
        }
    };
    let bound_bytes = if Reply::HASH && !Reply::SELECTOR {
        size_of::<Fields::BoundsSelection>()
    } else {
        0
    };
    if write_literal::<A, _, Fields::BoundsSelection, OPEN_RECIPE, Reply, true>(
        memory,
        sink,
        bound_bytes,
    )?
    .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    emit_scoped(&SEMANTIC_NAMESPACE_DOMAIN, EmissionMode::Identity, sink)
        .map_err(RecipeEmissionFailure::Emission)?;
    let bounds = recipe
        .bounds_bytes(bounds)
        .ok_or(RecipeEmissionFailure::MissingMember("bounds"))?;
    drop(preflight);
    let passive_source = Reply::HASH
        && Sink::PRESERVES_SOURCE_POLICY
        && memory.admission().live_memory_admission_is_passive()
        && memory.admission().local_source_checkpoint_is_inert();
    let bounds_written = if passive_source {
        write_preselected_member::<A, _, Reply, PRESELECTED_BOUNDS>(memory, sink, bounds)
    } else {
        write_member_group::<A, _, Reply, ()>(
            memory,
            sink,
            move |_| Some(bounds),
            || {
                &[
                    Literal(BOUNDS_PREFIX),
                    Member(0, "bounds"),
                    Literal(BOUNDS_SUFFIX),
                ]
            },
            GroupSelection::Borrowed,
            0,
        )
    };
    if bounds_written?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(passive_source))
}

fn emit_provider<'source, 'memory, 'resources: 'memory, A, S, Sink, Fields, Reply: RecipeReply>(
    memory: &ScopedMemory<'_, A>,
    sink: &mut Sink,
    recipe: &Fields,
    index: usize,
) -> RecipeEmission<A::Error>
where
    A: ResourceAdmission + ?Sized + 'resources,
    S: StoredValueSpan,
    Sink: RecipeSink,
    Fields: RecipeMembers<'source, 'memory, 'resources, A>,
{
    let name = RECIPE_FIELDS
        .get(index)
        .ok_or(RecipeEmissionFailure::Projection(
            ProjectionError::UnreportedTypedFailure,
        ))?;
    let missing = || RecipeEmissionFailure::MissingMember(name);
    if let Some(workspace) = Fields::PROVED_FIELD_WORKSPACE
        && memory.admission().local_source_checkpoint_is_inert()
    {
        let selection = workspace.max(recipe.field_workspace());
        let provider = {
            let receiving = frame_admission_bytes::<A>();
            let frame = size_of::<MemoryReservation<'_, '_, A>>();
            // The admission attempt owns the tentative frame. After it is
            // selected the frame coexists with the write check or the selector.
            let checking = frame + write_checkpoint_bytes(memory);
            let transferred = size_of::<
                Result<
                    ControlFlow<(), MemoryReservation<'_, '_, A>>,
                    WriteCheckpointFailure<A::Error>,
                >,
            >();
            let choosing = frame + selection.max(size_of::<Option<CompactProvider<'_>>>());
            let bytes = receiving.max(checking).max(transferred).max(choosing) as u64;
            let bytes = recipe_write_bytes::<A, Reply>(bytes)
                .saturating_sub(proved_selection_credit::<A, Reply>() as u64);
            let ControlFlow::Continue(_frame) = admit_frame(memory, bytes)? else {
                return Ok(ControlFlow::Break(()));
            };
            if recipe.field_bytes(index).ok_or_else(missing)? == b"null" {
                None
            } else {
                Some(recipe.proved_provider(index).ok_or_else(missing)?)
            }
        };
        return match provider {
            Some(provider) => emit_proved_provider::<A, _, Reply>(memory, sink, provider),
            None => write_literal::<A, _, (), NULL_PROVIDER, Reply, true>(memory, sink, 0),
        };
    }
    if recipe.field_bytes(index).ok_or_else(missing)? == b"null" {
        return write_literal::<A, _, (), NULL_PROVIDER, Reply, false>(memory, sink, 0);
    }
    let bytes = precision_wire_model::checked_workspace_size(
        Fields::REPLAY_DOCUMENT_BYTES as u64,
        &[
            size_of::<CanonicalStoredValue<'_, '_, '_, '_, A>>(),
            size_of::<&[u8]>(),
            size_of::<Option<RecipeEmission<A::Error>>>(),
            size_of::<usize>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(RecipeEmissionFailure::Projection)?;
    let ControlFlow::Continue(_frame) = admit_frame(memory, bytes)? else {
        return Ok(ControlFlow::Break(()));
    };
    recipe
        .with_field(index, |provider| {
            emit_provider_fields::<A, S, _, Reply>(memory, sink, &provider)
        })
        .ok_or_else(missing)?
}

fn emit_provider_fields<A, S: StoredValueSpan, Sink: RecipeSink, Reply: RecipeReply>(
    memory: &ScopedMemory<'_, A>,
    sink: &mut Sink,
    provider: &CanonicalStoredValue<'_, '_, '_, '_, A>,
) -> RecipeEmission<A::Error>
where
    A: ResourceAdmission + ?Sized,
{
    let ControlFlow::Continue(provider) = provider
        .members_with_spans::<{ PROVIDER_FIELDS.len() }, S>(&PROVIDER_FIELDS)
        .map_err(RecipeEmissionFailure::Replay)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let provider = provider.ok_or(RecipeEmissionFailure::MissingMember("provider"))?;
    let selection =
        size_of::<Option<CanonicalStoredValue<'_, '_, '_, '_, A>>>() + size_of::<Option<&[u8]>>();
    let declared = provider
        .get(1)
        .ok_or(RecipeEmissionFailure::MissingMember(
            "provider.declared_semantics",
        ))?
        .bytes();
    emit_provider_groups::<A, _, Reply>(
        memory,
        sink,
        |index| provider.get(index).map(|value| value.bytes()),
        GroupSelection::Replay(selection),
        declared == b"null",
    )
}

#[derive(Clone, Copy)]
struct ProviderMember {
    name: &'static str,
    path: &'static str,
    semantic_index: usize,
    stored_index: u8,
}

impl ProviderMember {
    const fn new(name: &'static str, path: &'static str, semantic_index: usize) -> Self {
        Self {
            name,
            path,
            semantic_index,
            stored_index: stored_ordinal(
                name,
                &<ProviderDescriptor as StoredObjectModel<6>>::MEMBERS,
            ),
        }
    }

    const fn replay(self) -> RecipePart {
        RecipePart::Member(self.semantic_index, self.path)
    }
}

const CONFIGURATION: ProviderMember =
    ProviderMember::new("configuration", "provider.configuration", 0);
const DECLARED: ProviderMember =
    ProviderMember::new("declared_semantics", "provider.declared_semantics", 1);
const INPUTS: ProviderMember = ProviderMember::new("frozen_inputs", "provider.frozen_inputs", 2);
const NAME: ProviderMember = ProviderMember::new("name", "provider.name", 3);
const VERSION: ProviderMember = ProviderMember::new("version", "provider.version", 4);
const ARTIFACT: ProviderMember = ProviderMember::new("artifact", "provider.artifact", 5);

const PROVIDER_FIELDS: [&str; 6] = [
    CONFIGURATION.name,
    DECLARED.name,
    INPUTS.name,
    NAME.name,
    VERSION.name,
    ARTIFACT.name,
];

struct ProviderPair {
    first: ProviderMember,
    second: ProviderMember,
    prefix: &'static [u8],
    separator: &'static [u8],
    suffix: &'static [u8],
    checks_declared_semantics: bool,
}

impl ProviderPair {
    const fn replay_parts(&self) -> [RecipePart; 5] {
        [
            RecipePart::Literal(self.prefix),
            self.first.replay(),
            RecipePart::Literal(self.separator),
            self.second.replay(),
            RecipePart::Literal(self.suffix),
        ]
    }
}

trait ProviderPairPlan {
    const PAIR: ProviderPair;
    const REPLAY: [RecipePart; 5] = Self::PAIR.replay_parts();
}

struct ProviderHeader;
impl ProviderPairPlan for ProviderHeader {
    const PAIR: ProviderPair = ProviderPair {
        first: CONFIGURATION,
        second: DECLARED,
        prefix: b"{\"configuration\":",
        separator: b",\"declared_semantics\":",
        suffix: b",\"exact\":",
        checks_declared_semantics: true,
    };
}

struct ProviderRealisation;
impl ProviderPairPlan for ProviderRealisation {
    const PAIR: ProviderPair = ProviderPair {
        first: VERSION,
        second: ARTIFACT,
        prefix: b"[",
        separator: b",",
        suffix: b"]",
        checks_declared_semantics: false,
    };
}

struct ProviderFooter;
impl ProviderPairPlan for ProviderFooter {
    const PAIR: ProviderPair = ProviderPair {
        first: INPUTS,
        second: NAME,
        prefix: b",\"frozen_inputs\":",
        separator: b",\"name\":",
        suffix: b"}",
        checks_declared_semantics: false,
    };
}

type ProviderPairReply<'source, Admission> =
    Result<ControlFlow<(), (CompactProvider<'source>, bool)>, RecipeEmissionFailure<Admission>>;

fn emit_proved_provider<A, Sink: RecipeSink, Reply: RecipeReply>(
    memory: &ScopedMemory<'_, A>,
    sink: &mut Sink,
    provider: CompactProvider<'_>,
) -> RecipeEmission<A::Error>
where
    A: ResourceAdmission + ?Sized,
{
    let ControlFlow::Continue((provider, needs_exact)) =
        write_proved_provider_pair::<A, _, ProviderHeader, Reply>(memory, sink, provider)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let provider = if needs_exact {
        let ControlFlow::Continue((provider, _)) =
            write_proved_provider_pair::<A, _, ProviderRealisation, Reply>(memory, sink, provider)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        provider
    } else {
        if write_literal::<A, _, (), NULL_PROVIDER, Reply, false>(
            memory,
            sink,
            size_of_val(&provider),
        )?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        provider
    };
    write_proved_provider_pair::<A, _, ProviderFooter, Reply>(memory, sink, provider)
        .map(|flow| flow.map_continue(|_| ()))
}

type SelectedProviderReply<'source, Admission> = Result<
    ControlFlow<(), (CompactProvider<'source>, [CompactStoredSpan; 2], bool)>,
    RecipeEmissionFailure<Admission>,
>;

fn select_proved_provider_pair<
    'source,
    A,
    Sink: RecipeSink,
    Pair: ProviderPairPlan,
    Reply: RecipeReply,
>(
    memory: &ScopedMemory<'_, A>,
    provider: CompactProvider<'source>,
) -> SelectedProviderReply<'source, A::Error>
where
    A: ResourceAdmission + ?Sized,
{
    let parts = || -> &'static [RecipePart] { &Pair::REPLAY };
    if emission_checkpoint(memory)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let receipt_bytes = pair_selection_bytes::<A, Sink, Reply>(size_of_val(&parts));
    let select = |provider: CompactProvider<'source>,
                  [first, second]: [Option<CompactStoredSpan>; 2]| {
        let first = first.ok_or(RecipeEmissionFailure::MissingMember(
            const { Pair::PAIR.first.path },
        ))?;
        let second = second.ok_or(RecipeEmissionFailure::MissingMember(
            const { Pair::PAIR.second.path },
        ))?;
        let exact =
            Pair::PAIR.checks_declared_semantics && provider.member_bytes(second) == Some(b"null");
        Ok::<_, RecipeEmissionFailure<A::Error>>((provider, first, second, exact))
    };
    let (provider, compact) = if Reply::HASH
        && receipt_bytes == 0
        && size_of::<A::Registration>() == 0
        && memory.admission().local_source_checkpoint_is_inert()
    {
        // The vacant reply admits the complete pair selection on this account.
        // Preserve the live admission and select its cause before decoding.
        let (provider, selection) = match memory.reserve(0).map(|selection| (provider, selection)) {
            Ok(selected) => selected,
            Err(source) => {
                match precision_wire_model::projection_checkpoint() {
                    Ok(ControlFlow::Continue(())) => {}
                    Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                    Err(cause) => {
                        drop(source);
                        return Err(RecipeEmissionFailure::Projection(cause));
                    }
                }
                return Err(WriteCheckpointFailure::Admission(source).into());
            }
        };
        let ready = (|| -> Result<ControlFlow<(), bool>, ProjectionError> {
            if precision_wire_model::projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            if memory.admission().local_source_checkpoint_is_inert() {
                return Ok(inert_write_checkpoint()?.map_continue(|()| true));
            }
            Ok(ControlFlow::Continue(false))
        })();
        // Registration storage is sealed. This empty numeric debit owns no
        // cumulative receipt, so it retires before selection or typed return.
        drop(selection);
        let ready = ready.map(|flow| flow.map_continue(|ready| (provider, ready)));
        match ready {
            Ok(ControlFlow::Continue((provider, true))) => {
                let (provider, pair) = provider.select_pair([
                    const { Pair::PAIR.first.stored_index },
                    const { Pair::PAIR.second.stored_index },
                ]);
                (provider, Some(pair))
            }
            Ok(ControlFlow::Continue((provider, false))) => (provider, None),
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => return Err(RecipeEmissionFailure::Projection(source)),
        }
    } else {
        (provider, None)
    };
    let (provider, first, second, exact) = if let Some(pair) = compact {
        select(provider, pair)?
    } else {
        let selecting = CompactProvider::MEMBER_WORKSPACE + size_of::<Option<CompactStoredSpan>>();
        let receiving = frame_admission_bytes::<A>();
        let required = precision_wire_model::checked_workspace_size(
            selecting.max(receiving) as u64,
            &[
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<(&ScopedMemory<'_, A>, &mut Sink)>(),
                size_of_val(&provider),
                size_of::<&CompactProvider<'_>>(),
                size_of_val(&parts),
            ],
        )
        .map_err(RecipeEmissionFailure::Projection)?;
        let bytes = recipe_write_bytes::<A, Reply>(required)
            .saturating_sub(proved_selection_credit::<A, Reply>() as u64);
        let ControlFlow::Continue(_selection) = admit_frame(memory, bytes)? else {
            return Ok(ControlFlow::Break(()));
        };
        let first = provider
            .member_span(const { Pair::PAIR.first.stored_index })
            .ok_or(RecipeEmissionFailure::MissingMember(
                const { Pair::PAIR.first.path },
            ))?;
        let second = provider
            .member_span(const { Pair::PAIR.second.stored_index })
            .ok_or(RecipeEmissionFailure::MissingMember(
                const { Pair::PAIR.second.path },
            ))?;
        select(provider, [Some(first), Some(second)])?
    };
    Ok(ControlFlow::Continue((provider, [first, second], exact)))
}

fn pair_selection_bytes<A: ResourceAdmission + ?Sized, Sink: RecipeSink, Reply: RecipeReply>(
    parts_bytes: usize,
) -> u64 {
    let active = size_of::<(&ScopedMemory<'_, A>, &mut Sink, CompactProvider<'_>)>() + parts_bytes;
    let receiving = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>();
    let checking = size_of::<Result<ControlFlow<(), bool>, ProjectionError>>();
    let setup = (active + receiving)
        .max(active + size_of::<MemoryReservation<'_, '_, A>>() + checking)
        .max(size_of::<Result<(), A::Error>>() + checking);
    let required = setup.max(active + CompactProvider::PAIR_WORKSPACE) as u64;
    recipe_write_bytes::<A, Reply>(required)
        .saturating_sub(proved_selection_credit::<A, Reply>() as u64)
}

fn write_proved_provider_pair<
    'source,
    A,
    Sink: RecipeSink,
    Pair: ProviderPairPlan,
    Reply: RecipeReply,
>(
    memory: &ScopedMemory<'_, A>,
    sink: &mut Sink,
    provider: CompactProvider<'source>,
) -> ProviderPairReply<'source, A::Error>
where
    A: ResourceAdmission + ?Sized,
{
    let ControlFlow::Continue((provider, [first, second], exact)) =
        select_proved_provider_pair::<A, Sink, Pair, Reply>(memory, provider)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let parts = || -> &'static [RecipePart] { &Pair::REPLAY };
    let base =
        size_of::<(&mut Sink, CompactProvider<'_>)>() + size_of::<bool>() + size_of_val(&parts);
    let projection = size_of::<Result<ControlFlow<()>, ProjectionError>>();
    let admission = size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>();
    let preparation = base
        + size_of::<[CompactStoredSpan; 2]>()
        + size_of::<&ScopedMemory<'_, A>>()
        + projection.max(admission);
    // Each span is consumed as its slice enters a chunk loop. The other
    // span is the only selection that persists through a chunk checkpoint.
    let writing = base
        + size_of::<CompactStoredSpan>()
        + chunk_workspace::<ProjectionError, Sink::WriteError>(projection);
    let required = preparation.max(writing) as u64;
    let debit = recipe_write_bytes::<A, Reply>(required)
        .saturating_sub(proved_selection_credit::<A, Reply>() as u64);
    let provider = if Reply::HASH
        && debit == 0
        && Sink::PRESERVES_SOURCE_POLICY
        && memory.admission().live_memory_admission_is_passive()
        && size_of::<A::Registration>() == 0
        && memory.admission().local_source_checkpoint_is_inert()
    {
        if inert_write_checkpoint()
            .map_err(RecipeEmissionFailure::Projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let (provider, empty) = match memory.reserve(0).map(|empty| (provider, empty)) {
            Ok(prepared) => prepared,
            Err(source) => {
                match precision_wire_model::projection_checkpoint() {
                    Ok(ControlFlow::Continue(())) => {}
                    Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                    Err(cause) => {
                        drop(source);
                        return Err(RecipeEmissionFailure::Projection(cause));
                    }
                }
                return Err(RecipeEmissionFailure::Admission(source));
            }
        };
        drop(empty);
        if precision_wire_model::projection_checkpoint()
            .map_err(RecipeEmissionFailure::Projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if memory.admission().local_source_checkpoint_is_inert() {
            if inert_write_checkpoint()
                .map_err(RecipeEmissionFailure::Projection)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            return write_inert_provider_pair::<A, _, Pair>(sink, provider, [first, second], exact);
        }
        provider
    } else {
        provider
    };
    // Both extents have replaced their selector. The writer lends one at a time.
    let proof = &provider;
    let field = move |index| match index {
        index if index == Pair::PAIR.first.semantic_index => proof.member_bytes(first),
        index if index == Pair::PAIR.second.semantic_index => proof.member_bytes(second),
        _ => None,
    };
    let resident = size_of_val(&provider) + size_of::<bool>();
    let slice_access = size_of::<Option<&[u8]>>() + size_of::<(usize, usize)>();
    let selection = GroupSelection::Proved(slice_access);
    let written =
        write_member_group::<A, _, Reply, ()>(memory, sink, field, parts, selection, resident)?;
    Ok(written.map_continue(|()| (provider, exact)))
}

/// Emits one completely selected pair without retaining a field selector.
fn write_inert_provider_pair<'source, A, Sink: RecipeSink, Pair: ProviderPairPlan>(
    sink: &mut Sink,
    provider: CompactProvider<'source>,
    [first, second]: [CompactStoredSpan; 2],
    exact: bool,
) -> ProviderPairReply<'source, A::Error>
where
    A: ResourceAdmission + ?Sized,
{
    let written = (move || {
        if write_chunk(sink, Pair::PAIR.prefix, inert_write_checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let bytes = provider
            .member_bytes(first)
            .ok_or(WriteGroupFailure::Missing(const { Pair::PAIR.first.path }))?;
        if write_chunks(sink, bytes, inert_write_checkpoint)?.is_break()
            || write_chunk(sink, Pair::PAIR.separator, inert_write_checkpoint)?.is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let bytes = provider
            .member_bytes(second)
            .ok_or(WriteGroupFailure::Missing(const { Pair::PAIR.second.path }))?;
        if write_chunks(sink, bytes, inert_write_checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if write_chunk(sink, Pair::PAIR.suffix, inert_write_checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let finalized = inert_write_checkpoint().map_err(WriteGroupFailure::Checkpoint)?;
        Ok(finalized.map_continue(|()| (provider, exact)))
    })();
    written.map_err(|failure| {
        group_failure::<A::Error, Sink, _>(failure, RecipeEmissionFailure::Projection)
    })
}

fn emit_provider_groups<'source, A, Sink: RecipeSink, Reply: RecipeReply>(
    memory: &ScopedMemory<'_, A>,
    sink: &mut Sink,
    field: impl Fn(usize) -> Option<&'source [u8]>,
    selection: GroupSelection,
    needs_exact: bool,
) -> RecipeEmission<A::Error>
where
    A: ResourceAdmission + ?Sized,
{
    let resident = size_of_val(&field) + size_of::<bool>();
    if write_member_group::<A, _, Reply, ()>(
        memory,
        sink,
        &field,
        || &ProviderHeader::REPLAY,
        selection,
        resident,
    )?
    .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let exact = if needs_exact {
        write_member_group::<A, _, Reply, ()>(
            memory,
            sink,
            &field,
            || &ProviderRealisation::REPLAY,
            selection,
            resident,
        )
    } else {
        write_literal::<A, _, (), NULL_PROVIDER, Reply, false>(memory, sink, resident)
    };
    if exact?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    write_member_group::<A, _, Reply, ()>(
        memory,
        sink,
        &field,
        || &ProviderFooter::REPLAY,
        selection,
        resident,
    )
}

fn bound_members<'source, 'memory, 'resources: 'memory, A, S, Fields>(
    memory: &ScopedMemory<'_, A>,
    recipe: &Fields,
    bounds: &[u8],
    already_checked: bool,
) -> Result<ControlFlow<(), ResourceMembers>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized + 'resources,
    S: StoredValueSpan,
    Fields: RecipeMembers<'source, 'memory, 'resources, A>,
{
    if !already_checked {
        let ControlFlow::Continue(validated) =
            open_stored_resource_map(bounds, memory).map_err(replay_source_failure)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        if let Some(map) = validated {
            return Ok(ControlFlow::Continue(map.bounds().collect()));
        }
    }
    let bytes = precision_wire_model::checked_workspace_size(
        Fields::REPLAY_DOCUMENT_BYTES as u64,
        &[
            size_of::<[&str; ResourceBound::COUNT]>(),
            size_of::<ResourceMembers>(),
            size_of::<Result<ControlFlow<(), ResourceMembers>, DerivedError>>(),
            size_of::<MemoryReservation<'_, '_, A>>(),
        ],
    )
    .map_err(DerivedError::from)?;
    let ControlFlow::Continue(_frame) = admit_frame(memory, bytes)? else {
        return Ok(ControlFlow::Break(()));
    };
    let mut names = [""; ResourceBound::COUNT];
    for (name, bound) in names.iter_mut().zip(ResourceBound::iter()) {
        *name = bound.name();
    }
    recipe
        .with_field(0, |bounds| load_bound_members::<A, S>(&bounds, &names))
        .ok_or_else(|| missing("bounds"))?
}

fn load_bound_members<A, S>(
    bounds: &CanonicalStoredValue<'_, '_, '_, '_, A>,
    names: &[&str; ResourceBound::COUNT],
) -> Result<ControlFlow<(), ResourceMembers>, DerivedError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    S: StoredValueSpan,
{
    let ControlFlow::Continue(bounds) = bounds
        .members_with_spans::<{ ResourceBound::COUNT }, S>(names)
        .map_err(replay_source_failure)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    let bounds = bounds.ok_or_else(|| missing("bounds"))?;
    let mut members = ResourceMembers::default();
    for (index, bound) in ResourceBound::iter().enumerate() {
        if bounds.get(index).is_some() {
            members.insert(bound);
        }
    }
    Ok(ControlFlow::Continue(members))
}

enum RecipePart {
    Literal(&'static [u8]),
    Member(usize, &'static str),
}

const OPEN_RECIPE: bool = true;
const NULL_PROVIDER: bool = false;
const BOUNDS_PREFIX: &[u8] = b",{\"bounds\":";
const BOUNDS_SUFFIX: &[u8] = b",\"decoder\":";

enum WriteCheckpointFailure<Admission> {
    Projection(ProjectionError),
    Admission(Admission),
}

impl<Admission: Error + 'static> From<WriteCheckpointFailure<Admission>>
    for RecipeEmissionFailure<Admission>
{
    fn from(failure: WriteCheckpointFailure<Admission>) -> Self {
        match failure {
            WriteCheckpointFailure::Projection(source) => Self::Projection(source),
            WriteCheckpointFailure::Admission(source) => Self::Admission(source),
        }
    }
}

impl<Admission: Error + Send + Sync + Into<DerivedError> + 'static>
    From<WriteCheckpointFailure<Admission>> for DerivedError
{
    fn from(failure: WriteCheckpointFailure<Admission>) -> Self {
        RecipeEmissionFailure::from(failure).into()
    }
}

/// Writes one fixed, nonempty chunk with the ordinary source checkpoints.
fn write_literal<
    A,
    Sink: RecipeSink,
    Selection,
    const OPEN: bool,
    Reply: RecipeReply,
    const SELECTOR_RETIRED: bool,
>(
    memory: &ScopedMemory<'_, A>,
    sink: &mut Sink,
    resident: usize,
) -> RecipeEmission<A::Error>
where
    A: ResourceAdmission + ?Sized,
{
    const {
        assert!(b"null".len() <= STORED_HASH_CHECKPOINT_BYTES);
    }
    let writing = size_of::<MemoryReservation<'_, '_, A>>()
        + write_checkpoint_bytes(memory).max(size_of::<Result<(), Sink::WriteError>>());
    let receiving = frame_admission_bytes::<A>();
    let required = precision_wire_model::checked_workspace_size(
        writing.max(receiving) as u64,
        &[
            size_of::<&ScopedMemory<'_, A>>(),
            size_of::<&mut Sink>(),
            resident,
        ],
    )
    .map_err(RecipeEmissionFailure::Projection)?;
    let mut bytes = recipe_write_bytes::<A, Reply>(required);
    if Reply::SELECTOR && SELECTOR_RETIRED {
        // The selector has retired before emission. A borrowed bounds
        // selection may still occupy part of its slot.
        let vacant = size_of::<CanonicalStoredValue<'_, '_, '_, '_, A>>()
            .saturating_sub(size_of::<Selection>());
        bytes = bytes.saturating_sub(vacant as u64);
    }
    if emission_checkpoint(memory)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let reserved = memory.reserve(bytes);
    let reserved = match precision_wire_model::projection_checkpoint_after(reserved) {
        Ok(ControlFlow::Continue(reserved)) => reserved,
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(source) => return Err(RecipeEmissionFailure::Projection(source)),
    };
    let frame = reserved.map_err(RecipeEmissionFailure::Admission)?;
    if write_checkpoint(memory)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let result = if OPEN {
        sink.write_chunk(b"[")
    } else {
        sink.write_chunk(b"null")
    };
    result
        .map_err(Sink::emission_failure)
        .map_err(RecipeEmissionFailure::Emission)?;
    if write_checkpoint(memory)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    drop(frame);
    emission_checkpoint(memory)
}

fn write_checkpoint_bytes<A: ResourceAdmission + ?Sized>(memory: &ScopedMemory<'_, A>) -> usize {
    let projection = size_of::<Result<ControlFlow<()>, ProjectionError>>();
    let checkpoint_reply = size_of::<Result<ControlFlow<()>, WriteCheckpointFailure<A::Error>>>();
    if memory.admission().local_source_checkpoint_is_inert() {
        checkpoint_reply.max(projection)
    } else {
        checkpoint_reply.max(stored_hash_checkpoint_reply_bytes::<A>())
    }
}

fn write_checkpoint<A: ResourceAdmission + ?Sized>(
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<()>, WriteCheckpointFailure<A::Error>> {
    if memory.admission().local_source_checkpoint_is_inert() {
        return inert_write_checkpoint().map_err(WriteCheckpointFailure::Projection);
    }
    stored_hash_checkpoint_with(
        memory,
        WriteCheckpointFailure::Projection,
        WriteCheckpointFailure::Admission,
    )
}

fn inert_write_checkpoint() -> Result<ControlFlow<()>, ProjectionError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    precision_wire_model::projection_checkpoint()
}

fn recipe_write_bytes<A: ResourceAdmission + ?Sized, Reply: RecipeReply>(required: u64) -> u64 {
    // The enclosing hash result is written after the writer has retired.
    if Reply::HASH {
        required.saturating_sub(size_of::<RecipeHashReply<A::Error>>() as u64)
    } else {
        required
    }
}

#[derive(Clone, Copy)]
enum GroupSelection {
    Borrowed,
    Proved(usize),
    ProvedAfterInput(usize),
    Replay(usize),
}

fn proved_selection_credit<A: ResourceAdmission + ?Sized, Reply: RecipeReply>() -> usize {
    if Reply::SELECTOR {
        size_of::<CanonicalStoredValue<'_, '_, '_, '_, A>>()
    } else {
        0
    }
}

const PRESELECTED_BOUNDS: bool = false;
const PRESELECTED_INPUT: bool = true;

fn write_preselected_member<A, Sink: RecipeSink, Reply: RecipeReply, const INPUT: bool>(
    memory: &ScopedMemory<'_, A>,
    sink: &mut Sink,
    value: &[u8],
) -> RecipeEmission<A::Error>
where
    A: ResourceAdmission + ?Sized,
{
    const INPUT_PREFIX: &[u8] = b",\"input\":";
    const INPUT_SUFFIX: &[u8] = b",\"load_origin\":";
    const {
        assert!(BOUNDS_PREFIX.len() <= STORED_HASH_CHECKPOINT_BYTES);
        assert!(BOUNDS_SUFFIX.len() <= STORED_HASH_CHECKPOINT_BYTES);
        assert!(INPUT_PREFIX.len() <= STORED_HASH_CHECKPOINT_BYTES);
        assert!(INPUT_SUFFIX.len() <= STORED_HASH_CHECKPOINT_BYTES);
    }
    let member = size_of::<&[u8]>();
    let checkpoint = size_of::<Result<ControlFlow<()>, ProjectionError>>();
    // The opening and closing literals are each one chunk. The selected
    // borrow moves into the chunk loop and no copy remains in a selector.
    let writing = size_of::<MemoryReservation<'_, '_, A>>()
        + chunk_workspace::<ProjectionError, Sink::WriteError>(checkpoint);
    let receiving = frame_admission_bytes::<A>() + member;
    let required = precision_wire_model::checked_workspace_size(
        writing.max(receiving) as u64,
        &[size_of::<(&ScopedMemory<'_, A>, &mut Sink)>()],
    )
    .map_err(RecipeEmissionFailure::Projection)?;
    if emission_checkpoint(memory)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = recipe_write_bytes::<A, Reply>(required)
        .saturating_sub(proved_selection_credit::<A, Reply>() as u64);
    let reserved = match precision_wire_model::projection_checkpoint_after(memory.reserve(bytes)) {
        Ok(ControlFlow::Continue(reserved)) => reserved,
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(source) => return Err(RecipeEmissionFailure::Projection(source)),
    };
    let frame = match reserved {
        Ok(frame) => frame,
        Err(source) => return Err(RecipeEmissionFailure::Admission(source)),
    };
    if inert_write_checkpoint()
        .map_err(RecipeEmissionFailure::Projection)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let written = match write_chunk(
        sink,
        if INPUT { INPUT_PREFIX } else { BOUNDS_PREFIX },
        inert_write_checkpoint,
    ) {
        Ok(ControlFlow::Continue(())) => match write_chunks(sink, value, inert_write_checkpoint) {
            Ok(ControlFlow::Continue(())) => write_chunk(
                sink,
                if INPUT { INPUT_SUFFIX } else { BOUNDS_SUFFIX },
                inert_write_checkpoint,
            ),
            result => result,
        },
        result => result,
    };
    drop(frame);
    finish_group::<A::Error, Sink, _>(written, RecipeEmissionFailure::Projection, || {
        emission_checkpoint(memory)
    })
}

fn write_member_group<'source, A, Sink: RecipeSink, Reply: RecipeReply, Input>(
    memory: &ScopedMemory<'_, A>,
    sink: &mut Sink,
    field: impl Fn(usize) -> Option<&'source [u8]>,
    parts: impl Fn() -> &'static [RecipePart],
    selection: GroupSelection,
    resident: usize,
) -> RecipeEmission<A::Error>
where
    A: ResourceAdmission + ?Sized,
{
    let checkpoint = write_checkpoint_bytes(memory);
    let proved = matches!(
        selection,
        GroupSelection::Proved(_) | GroupSelection::ProvedAfterInput(_)
    );
    let (selection, vacant) = match selection {
        GroupSelection::Borrowed => {
            let slice = size_of::<Option<&[u8]>>();
            // A previously selected slice has retired the canonical value.
            // Its vacant storage is available only in the enclosing hash.
            let vacant = proved_selection_credit::<A, Reply>().saturating_sub(slice) as u64;
            (slice, vacant)
        }
        GroupSelection::Proved(bytes) => (bytes, proved_selection_credit::<A, Reply>() as u64),
        GroupSelection::ProvedAfterInput(bytes) => {
            // The hash frame admitted the request literal until its last write.
            // These groups run after that borrow has retired.
            let input = if Reply::HASH { size_of::<Input>() } else { 0 };
            (
                bytes,
                (proved_selection_credit::<A, Reply>() + input) as u64,
            )
        }
        GroupSelection::Replay(bytes) => (bytes, 0),
    };
    let chunks = chunk_workspace::<WriteCheckpointFailure<A::Error>, Sink::WriteError>(checkpoint);
    let cursor = size_of::<(u8, Range<u8>)>();
    let selecting = selection.max(size_of::<(usize, Option<&RecipePart>)>());
    let frame = size_of::<MemoryReservation<'_, '_, A>>();
    let active = frame + cursor + selecting.max(chunks);
    let receiving = frame_admission_bytes::<A>();
    let transferring = size_of::<
        Result<ControlFlow<(), MemoryReservation<'_, '_, A>>, WriteCheckpointFailure<A::Error>>,
    >();
    let resident = [
        size_of::<&mut Sink>(),
        size_of_val(&field),
        size_of_val(&parts),
        resident,
    ];
    let need = |temporary| {
        precision_wire_model::checked_workspace_size(temporary, &resident)
            .map_err(RecipeEmissionFailure::Projection)
    };
    if emission_checkpoint(memory)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    if proved
        && Reply::HASH
        && Sink::PRESERVES_SOURCE_POLICY
        && memory.admission().live_memory_admission_is_passive()
        && memory.admission().local_source_checkpoint_is_inert()
    {
        let opening = size_of::<&ScopedMemory<'_, A>>() + receiving.max(checkpoint);
        let projection = size_of::<Result<ControlFlow<()>, ProjectionError>>();
        let emitting = cursor
            + selecting.max(chunk_workspace::<ProjectionError, Sink::WriteError>(
                projection,
            ));
        let required = need(opening.max(emitting) as u64)?;
        if recipe_write_bytes::<A, Reply>(required) <= vacant {
            // The vacant reply admits this group. Finish the original
            // numeric check before the writer starts using that space.
            match check_admitted_group(memory) {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                Err(source) => {
                    drop((field, parts));
                    return Err(source.into());
                }
            }
            let Ok(count) = u8::try_from(parts().len()) else {
                drop((field, parts));
                return Err(RecipeEmissionFailure::Projection(
                    ProjectionError::WorkspaceSizeOverflow,
                ));
            };
            let written = write_group_parts(sink, field, parts, count, inert_write_checkpoint);
            return finish_group::<A::Error, Sink, _>(
                written,
                RecipeEmissionFailure::Projection,
                || inert_write_checkpoint().map_err(RecipeEmissionFailure::Projection),
            );
        }
    }
    let workspace =
        need((size_of::<&ScopedMemory<'_, A>>() + active.max(receiving).max(transferring)) as u64)?;
    let bytes = recipe_write_bytes::<A, Reply>(workspace).saturating_sub(vacant);
    let ControlFlow::Continue(frame) = admit_frame(memory, bytes)? else {
        return Ok(ControlFlow::Break(()));
    };
    let count = u8::try_from(parts().len())
        .map_err(|_| RecipeEmissionFailure::Projection(ProjectionError::WorkspaceSizeOverflow))?;
    let written = write_group_parts(sink, field, parts, count, move || write_checkpoint(memory));
    drop(frame);
    finish_group::<A::Error, Sink, _>(written, Into::into, || emission_checkpoint(memory))
}

fn check_admitted_group<A: ResourceAdmission + ?Sized>(
    memory: &ScopedMemory<'_, A>,
) -> Result<ControlFlow<()>, WriteCheckpointFailure<A::Error>> {
    let tentative = match precision_wire_model::projection_checkpoint_after(memory.reserve(0)) {
        Ok(ControlFlow::Continue(tentative)) => tentative,
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(source) => return Err(WriteCheckpointFailure::Projection(source)),
    };
    match tentative {
        Ok(frame) => drop(frame),
        Err(source) => return Err(WriteCheckpointFailure::Admission(source)),
    }
    inert_write_checkpoint().map_err(WriteCheckpointFailure::Projection)
}

fn finish_group<Admission, Sink: RecipeSink, Checkpoint>(
    written: WriteGroupReply<Checkpoint, Sink::WriteError>,
    checkpoint: impl FnOnce(Checkpoint) -> RecipeEmissionFailure<Admission>,
    complete: impl FnOnce() -> RecipeEmission<Admission>,
) -> RecipeEmission<Admission>
where
    Admission: Error + 'static,
{
    match written {
        Ok(ControlFlow::Continue(())) => complete(),
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Err(failure) => Err(group_failure::<Admission, Sink, _>(failure, checkpoint)),
    }
}

fn group_failure<Admission, Sink: RecipeSink, Checkpoint>(
    failure: WriteGroupFailure<Checkpoint, Sink::WriteError>,
    checkpoint: impl FnOnce(Checkpoint) -> RecipeEmissionFailure<Admission>,
) -> RecipeEmissionFailure<Admission>
where
    Admission: Error + 'static,
{
    match failure {
        WriteGroupFailure::Checkpoint(source) => checkpoint(source),
        WriteGroupFailure::Missing(name) => RecipeEmissionFailure::MissingMember(name),
        WriteGroupFailure::Sink(source) => {
            RecipeEmissionFailure::Emission(Sink::emission_failure(source))
        }
        WriteGroupFailure::Plan => {
            RecipeEmissionFailure::Projection(ProjectionError::UnreportedTypedFailure)
        }
    }
}

enum WriteGroupFailure<Checkpoint, Write> {
    Checkpoint(Checkpoint),
    Missing(&'static str),
    Sink(Write),
    Plan,
}

type WriteGroupReply<Checkpoint, Write> =
    Result<ControlFlow<()>, WriteGroupFailure<Checkpoint, Write>>;

fn chunk_workspace<Checkpoint, Write>(checkpoint: usize) -> usize {
    type Slice<'a> = &'a [u8];
    // The chunk and tail replace their original slice. The next checkpoint
    // runs with only the tail after the sink's reply has retired.
    let split = size_of::<(Slice<'_>, usize)>().max(size_of::<(Slice<'_>, Slice<'_>)>());
    let offering = size_of::<(Slice<'_>, Slice<'_>)>() + size_of::<Result<(), Write>>();
    let checking = size_of::<Slice<'_>>() + checkpoint;
    let completed = size_of::<WriteGroupReply<Checkpoint, Write>>();
    split.max(offering).max(checking).max(completed)
}

fn write_group_parts<'source, Sink: RecipeSink, Checkpoint>(
    sink: &mut Sink,
    field: impl Fn(usize) -> Option<&'source [u8]>,
    parts: impl Fn() -> &'static [RecipePart],
    count: u8,
    checkpoint: impl Fn() -> Result<ControlFlow<()>, Checkpoint> + Copy,
) -> WriteGroupReply<Checkpoint, Sink::WriteError> {
    // Check the complete group before any bytes reach the sink.
    for slot in 0..count {
        let part = parts()
            .get(usize::from(slot))
            .ok_or(WriteGroupFailure::Plan)?;
        if let RecipePart::Member(index, name) = part {
            field(*index).ok_or(WriteGroupFailure::Missing(name))?;
        }
    }
    for slot in 0..count {
        let part = parts()
            .get(usize::from(slot))
            .ok_or(WriteGroupFailure::Plan)?;
        let bytes = match part {
            RecipePart::Literal(bytes) => *bytes,
            RecipePart::Member(index, name) => {
                field(*index).ok_or(WriteGroupFailure::Missing(name))?
            }
        };
        if write_chunks(sink, bytes, checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(()))
}

fn write_chunks<Checkpoint, Sink: RecipeSink>(
    sink: &mut Sink,
    mut remaining: &[u8],
    mut checkpoint: impl FnMut() -> Result<ControlFlow<()>, Checkpoint>,
) -> WriteGroupReply<Checkpoint, Sink::WriteError> {
    const {
        assert!(STORED_HASH_CHECKPOINT_BYTES > 0);
    }
    while !remaining.is_empty() {
        let length = remaining.len().min(STORED_HASH_CHECKPOINT_BYTES);
        let (bytes, tail) = remaining.split_at(length);
        remaining = tail;
        sink.write_chunk(bytes).map_err(WriteGroupFailure::Sink)?;
        if checkpoint()
            .map_err(WriteGroupFailure::Checkpoint)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
    }
    Ok(ControlFlow::Continue(()))
}

fn write_chunk<Checkpoint, Sink: RecipeSink>(
    sink: &mut Sink,
    bytes: &[u8],
    checkpoint: impl FnOnce() -> Result<ControlFlow<()>, Checkpoint>,
) -> WriteGroupReply<Checkpoint, Sink::WriteError> {
    sink.write_chunk(bytes).map_err(WriteGroupFailure::Sink)?;
    checkpoint().map_err(WriteGroupFailure::Checkpoint)
}

const fn frame_admission_bytes<A: ResourceAdmission + ?Sized>() -> usize {
    size_of::<
        Result<ControlFlow<(), Result<MemoryReservation<'_, '_, A>, A::Error>>, ProjectionError>,
    >()
}

fn admit_frame<'memory, 'resources, A>(
    memory: &'memory ScopedMemory<'resources, A>,
    bytes: u64,
) -> Result<
    ControlFlow<(), MemoryReservation<'memory, 'resources, A>>,
    WriteCheckpointFailure<A::Error>,
>
where
    A: ResourceAdmission + ?Sized,
{
    let reserved = match precision_wire_model::projection_checkpoint_after(memory.reserve(bytes)) {
        Ok(ControlFlow::Continue(reserved)) => reserved,
        Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        Err(source) => return Err(WriteCheckpointFailure::Projection(source)),
    };
    let reserved = reserved.map_err(WriteCheckpointFailure::Admission)?;
    Ok(write_checkpoint(memory)?.map_continue(|()| reserved))
}

fn emission_checkpoint<A: ResourceAdmission + ?Sized>(
    memory: &ScopedMemory<'_, A>,
) -> RecipeEmission<A::Error> {
    stored_hash_checkpoint_with(
        memory,
        RecipeEmissionFailure::Projection,
        RecipeEmissionFailure::Admission,
    )
}

fn required<
    'value,
    'source,
    'workspace,
    'resources,
    A: ResourceAdmission + ?Sized,
    const N: usize,
    S: StoredValueSpan,
>(
    fields: &'value CanonicalStoredValues<'_, 'source, 'workspace, 'resources, A, N, Infallible, S>,
    index: usize,
    name: &'static str,
) -> Result<CanonicalStoredValue<'value, 'source, 'workspace, 'resources, A>, DerivedError> {
    fields.get(index).ok_or_else(|| missing(name))
}

#[derive(Debug, thiserror::Error)]
#[error("canonical semantic recipe did not represent {0}")]
struct MissingField(&'static str);

fn missing(name: &'static str) -> DerivedError {
    row_failure(MissingField(name))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use precision_binary_model::VirtualAddress;
    use precision_claims::{FactKind, OutputScope};
    use precision_project_format::{
        ByteSink, CompareSink, EmissionError, encode_identity, encode_record, open_stored_root,
    };
    use precision_reproducibility::{ArtifactIdentity, ProviderName, ProviderVersion};
    use precision_resource_bounds::{
        DiagnosticContinuation, DiagnosticReservations, LiveMemoryReservation, ResourceBoundError,
        ResourceBounds,
    };
    use precision_types::TypeId;
    use precision_wire_model::Projection;
    use precision_wire_model_derive::{WireModel, WireSource};
    use serde::Serialize;

    use super::*;
    use crate::DerivedRecipe;

    #[derive(Debug, Serialize, WireModel, WireSource)]
    #[wire(view = RecipeEnvelopeView)]
    #[wire_source(error = RecipeEnvelopeSourceError)]
    struct RecipeEnvelope {
        recipe: DerivedRecipe,
    }

    struct StopAtOpaqueChunk<'capture>(&'capture precision_wire_model::TypedFailureCapture);

    impl EmissionSink for StopAtOpaqueChunk<'_> {
        fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
            assert!(bytes.len() <= STORED_HASH_CHECKPOINT_BYTES);
            if bytes.len() == STORED_HASH_CHECKPOINT_BYTES {
                assert_eq!(self.0.capture(), Ok(true));
            }
            Ok(())
        }
    }

    struct StopDuringAdmission<'capture> {
        bounds: ResourceBounds,
        capture: &'capture precision_wire_model::TypedFailureCapture,
    }

    impl ResourceAdmission for StopDuringAdmission<'_> {
        type Error = ResourceBoundError;

        type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;
        fn resource_refusal(&self, cause: ResourceBoundError) -> Self::Error {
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
            assert_eq!(self.capture.capture(), Ok(true));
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

        fn prepare_diagnostic_retention(
            &self,
            reservations: DiagnosticReservations<'_, '_>,
            resume: &mut DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            reservations.continue_live(resume);
            Ok(())
        }
    }

    struct FallibleSink<'a, S: ?Sized>(&'a mut S);

    impl<S: EmissionSink + ?Sized> EmissionSink for FallibleSink<'_, S> {
        fn accept(&mut self, bytes: &[u8]) -> Result<(), EmissionError> {
            self.0.accept(bytes)
        }
    }

    impl<S: EmissionSink + ?Sized> RecipeSink for FallibleSink<'_, S> {
        type WriteError = EmissionError;

        fn write_chunk(&mut self, bytes: &[u8]) -> Result<(), Self::WriteError> {
            self.accept(bytes)
        }

        fn emission_failure(error: Self::WriteError) -> EmissionError {
            error
        }
    }

    #[test]
    fn a_stop_during_admission_precedes_the_first_opaque_byte() {
        for limit in [0, u64::MAX] {
            let mut output = ByteSink::default();
            let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
                let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
                let admission = StopDuringAdmission { bounds, capture };
                let memory = ScopedMemory::new(&admission);
                assert!(
                    write_member_group::<_, _, UnreservedRecipeReply, ()>(
                        &memory,
                        &mut FallibleSink(&mut output),
                        |_| panic!("the original stop must precede selection of the output member"),
                        || &[RecipePart::Member(0, "bounds")],
                        GroupSelection::Borrowed,
                        0,
                    )
                    .unwrap()
                    .is_break()
                );
                assert_eq!(memory.retained_bytes(), 0);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(matches!(
                stopped,
                Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                    if source.kind() == std::io::ErrorKind::Interrupted
            ));
            assert_eq!(output.into_bytes().len(), 0);
        }
    }

    #[test]
    fn a_stop_during_literal_admission_precedes_the_opening_byte() {
        for limit in [0, u64::MAX] {
            let mut sink = ByteSink::default();
            let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
                let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
                let admission = StopDuringAdmission { bounds, capture };
                let memory = ScopedMemory::new(&admission);
                let written =
                    write_literal::<_, _, &[u8], OPEN_RECIPE, UnreservedRecipeReply, true>(
                        &memory,
                        &mut FallibleSink(&mut sink),
                        0,
                    )
                    .unwrap();
                assert!(written.is_break());
                assert_eq!(memory.retained_bytes(), 0);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(matches!(
                stopped,
                Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                    if source.kind() == std::io::ErrorKind::Interrupted
            ));
            assert_eq!(sink.into_bytes().len(), 0);
        }
    }

    #[test]
    fn canonical_recipe_members_match_the_complete_identity_encoding() {
        let mut recipe = recipe_with_escaped_provider();

        for declared in [false, true] {
            recipe.decoder.declared_semantics =
                declared.then(|| ProviderVersion::new("semantic𐐀\"\\").unwrap());
            recipe.request.additional_entries = if declared {
                vec![VirtualAddress::new(u64::MAX), VirtualAddress::new(7)]
            } else {
                Vec::new()
            };
            for metadata in [false, true] {
                let wide = declared && metadata;
                if wide {
                    recipe.decoder.frozen_inputs.resize(
                        1024,
                        precision_reproducibility::FrozenInputIdentity::of_content(b"captured"),
                    );
                }
                recipe.metadata = metadata.then(|| recipe.decoder.clone());
                let oracle =
                    encode_identity(&(SEMANTIC_NAMESPACE_DOMAIN, recipe.semantic())).unwrap();
                let expected = recipe.namespace().unwrap();
                let bytes = encode_record(&RecipeEnvelope {
                    recipe: recipe.clone(),
                })
                .unwrap();
                assert!(oracle.len() > STORED_HASH_CHECKPOINT_BYTES);
                let bounds = ResourceBounds::default();
                let memory = ScopedMemory::new(&bounds);
                let sibling = memory.reserve(32).unwrap();
                let row =
                    open_stored_root::<RecipeEnvelope, _>(&bytes, EmissionMode::Record, &memory)
                        .unwrap()
                        .continue_value()
                        .unwrap();
                let projected = row.with_source_members(&["recipe"], &mut |members| {
                    assert_eq!(members.supports_compact_value_spans(), !wide);
                    let mut compare = CompareSink::new(&oracle);
                    let selected = members.value_members(0, &RECIPE_FIELDS).unwrap().continue_value().unwrap().unwrap();
                    let mut frame = memory.reserve(
                        CanonicalStoredValue::<'_, '_, '_, '_, ResourceBounds>::REQUEST_INPUT_LITERAL_BYTES as u64,
                    ).unwrap();
                    let literal = selected.get(6).unwrap().request_input_literal(&frame);
                    if recipe.request.additional_entries.is_empty() {
                        assert_eq!(literal.unwrap(), encode_record(&recipe.request.input).unwrap());
                    } else {
                        assert!(literal.is_none());
                    }
                    let input = recipe_input::<_, WideStoredSpan, _>(&selected, &mut frame).unwrap().continue_value().unwrap();
                    drop(frame);
                    emit_recipe::<_, WideStoredSpan, _, _, UnreservedRecipeReply, _>(&memory, &selected, (|_| Some(input), None), &mut FallibleSink(&mut compare))
                        .unwrap().continue_value().unwrap();
                    compare.finish().unwrap();
                    let range = selected.object_range();
                    let locations = members.remember_members(&[0]).unwrap();
                    let member = row.rebind_member(&locations, 0).unwrap();
                    let (checked, proof) = namespace_from_record(&memory, member, true, 0).unwrap().continue_value().unwrap();
                    assert_eq!(checked.namespace, expected);
                    assert!(checked.bounds.contains(ResourceBound::InputSize));
                    assert!(checked.bounds.contains(ResourceBound::EntryCount));
                    assert!(!checked.bounds.contains(ResourceBound::PassMemory));
                    drop(proof);
                    let member = row.rebind_member(&locations, 0).unwrap();
                    let (facts, _proof) = namespace_from_record(&memory, member, false, 0).unwrap().continue_value().unwrap();
                    assert_eq!(facts.namespace, expected);
                    assert_eq!(facts.bounds, ResourceMembers::default());
                    assert_eq!(facts.range, range);
                    assert_eq!(&bytes[range], encode_record(&recipe).unwrap());
                    if !declared && !metadata {
                        let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
                            assert!(emit_recipe::<_, WideStoredSpan, _, _, UnreservedRecipeReply, _>(&memory, &selected, (|_| Some(input), None), &mut FallibleSink(&mut StopAtOpaqueChunk(capture)))
                                .unwrap().is_break());
                            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
                        });
                        assert!(matches!(
                            stopped,
                            Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                                if source.kind() == std::io::ErrorKind::Interrupted
                        ));
                    }
                    ControlFlow::Continue(())
                }).unwrap();
                assert_eq!(projected, Projection::Completed);
                assert_eq!(memory.retained_bytes(), 32);
                drop(sibling);
            }
        }
    }

    fn recipe_with_escaped_provider() -> DerivedRecipe {
        let mut recipe =
            crate::derived::tests::support::stored_header_with_frozen_inputs(256).recipe;
        recipe.decoder.name = ProviderName::new("test::𐐀\"\\name").unwrap();
        recipe.decoder.version = ProviderVersion::new("v𐐀\"\\").unwrap();
        recipe.decoder.artifact = ArtifactIdentity::new("artifact𐐀\"\\").unwrap();
        recipe.bounds = serde_json::from_value(serde_json::json!({
            ResourceBound::InputSize.name(): u64::MAX.to_string(),
            ResourceBound::EntryCount.name(): "7",
        }))
        .unwrap();
        recipe.scope = vec![
            OutputScope::Types {
                types: BTreeSet::from([TypeId::from_digest([1; 32]), TypeId::from_digest([2; 32])]),
                kinds: BTreeSet::from([FactKind::Comment, FactKind::Name]),
            },
            OutputScope::Address {
                input: recipe.request.input,
                stage: recipe.stage,
                kinds: BTreeSet::from([FactKind::CallTargets, FactKind::NoReturn]),
            },
        ];
        recipe
    }
}
