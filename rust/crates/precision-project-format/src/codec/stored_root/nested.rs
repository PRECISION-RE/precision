use crate::codec::stored_root::{StoredFieldsContext, StoredMemberContext};

use std::{
    cell::RefCell, convert::Infallible, error::Error, num::NonZeroU16, ops::ControlFlow,
    str::Utf8Error,
};

use justjson::parser::Token;
use precision_binary_model::{
    ImageStage, InputIdentity, InputIdentityParseError, SHA256_HEX_CHARS,
};
use precision_bounded_text::{BoundedText, BoundedTextSourceError, TextKind};
use precision_resource_bounds::{IdentityBounds, MemoryReservation, ResourceAdmission};
use precision_wire_model::{
    CollectionSourceError, ModelOperation, ModelProjectionError, Projection, ProjectionError,
    ScalarSourceError, SequenceModelError, SourceConstruction, SourceModel, SourceNode,
    SourcePosition, WireValue, checked_workspace_size, projection_checkpoint,
};

use super::element::{
    read_canonical_decimal, read_canonical_unsigned_number, read_canonical_unsigned_value,
};
use super::fieldwise::{
    StoredInspectionReply, has_complete_observed_fields, observed_terminal_workspace,
    project_fields, projected_member_reply_bytes, replay_observed_fields,
    validate_projected_fields,
};
use super::member_literal::{
    NUMBER_SCRATCH, TEXT_SCRATCH, bounded_text_literal, declared_member_value,
    declared_object_tail, object_tail, object_workspace, sha256_literal, u32_literal,
};
use super::member_validation::StoredMemberValidation;
use super::positions::{CompactStoredPositions, FieldwisePositions, ProvedLiteral};
use super::resource_map::{
    open_resource_prefix, prefix_workspace, prepare_prefix, validate_prefix,
};
use super::value::{
    SelectedObjectLayout, SelectedSourceSupport, checkpoint, checkpoint_reply_bytes,
    declared_selection_reply_bytes, inert_observed_position_scan_bytes,
    scan_selected_object_positions, select_inert_observed_positions, source_checkpoint_at,
    source_checkpoint_support_at,
};
use super::{
    CanonicalStoredMembers, EmissionError, EmissionMode, ModelSourceError, SourceDocument,
    StoredObjectModel, StoredScalar,
};
use crate::codec::source::{BUFFERED_RECURSION_LIMIT, ChargedPass, SourcePassContext};
use crate::codec::source::{ModelFlow, SourceFlow};
use crate::codec::{EmissionSink, SourceError, SourceEvent, SourceMode, emit_scoped, visit_source};

pub(super) type Emission<'sink> = Option<(EmissionMode, &'sink mut dyn EmissionSink)>;
pub(super) type Projected<A, D> = Result<Option<Projection>, ModelSourceError<A, D, EmissionError>>;

type SequenceCheckpoint<A, D> =
    Result<bool, ModelSourceError<A, SequenceModelError<D>, EmissionError>>;

fn starts_sequence_element(event: &SourceEvent<'_>) -> bool {
    event.depth == 1
        && !matches!(
            event.token,
            Token::ArrayEnd | Token::ObjectEnd | Token::Colon | Token::Comma
        )
}

enum ObservedFields {
    None,
    First,
    Complete,
}

struct BorrowedMemberFrame<'scope, 'workspace, 'resources, A: ResourceAdmission + ?Sized> {
    frame: &'scope mut MemoryReservation<'workspace, 'resources, A>,
    retained_before: u64,
}

impl<A: ResourceAdmission + ?Sized> Drop for BorrowedMemberFrame<'_, '_, '_, A> {
    fn drop(&mut self) {
        let additional = self.frame.retained_bytes() - self.retained_before;
        let restored = self.frame.shrink(additional);
        debug_assert!(restored);
    }
}

fn scalar_object_literal<'source, const N: usize>(
    source: &'source [u8],
    names: &[&str; N],
    scalars: &[StoredScalar; N],
    mut unsigned: impl FnMut(usize, u64),
) -> Option<&'source [u8]> {
    let tail = declared_object_tail(source, names, |index, rest| {
        Some(match scalars.get(index)? {
            StoredScalar::UnsignedNumber => {
                let (value, tail) = read_canonical_unsigned_value(rest)?;
                unsigned(index, value);
                tail
            }
            StoredScalar::DecimalString => {
                let (_, close) = read_canonical_decimal(rest.strip_prefix(b"\"")?)?;
                close.strip_prefix(b"\"")?
            }
            StoredScalar::Sha256 => rest.get(sha256_literal(rest)?.len()..)?,
        })
    })?;
    source.get(..source.len() - tail.len())
}

fn scan_unsigned_members<const N: usize>(
    source: &[u8],
    names: &[&str; N],
    mut visit: impl FnMut(usize, u64),
) -> Option<()> {
    let mut remaining = source.strip_prefix(b"{")?;
    for (index, name) in names.iter().enumerate() {
        remaining = declared_member_value(remaining, name, index == 0)?;
        let (value, tail) = read_canonical_unsigned_value(remaining)?;
        remaining = tail;
        visit(index, value);
    }
    remaining.strip_prefix(b"}").map(|_| ())
}

pub(super) fn reborrow_emission<'call>(emission: &'call mut Emission<'_>) -> Emission<'call> {
    emission.as_mut().map(|(mode, sink)| {
        let sink: &mut dyn EmissionSink = &mut **sink;
        (*mode, sink)
    })
}

pub(super) fn emit_value(
    emission: &mut Emission<'_>,
    value: &dyn WireValue,
) -> Result<ControlFlow<()>, EmissionError> {
    if let Some((mode, sink)) = emission {
        emit_scoped(value, *mode, *sink)?;
    }
    Ok(ControlFlow::Continue(()))
}

fn sha256_matches_key(literal: &[u8], expected: &[u8; SHA256_HEX_CHARS / 2]) -> bool {
    literal
        .get(1..)
        .and_then(|bytes| bytes.first_chunk())
        .is_some_and(|text| InputIdentity::matches_hexadecimal_digest(text, expected))
}

pub(super) const fn sha256_literal_decode_workspace() -> usize {
    size_of::<Result<InputIdentity, InputIdentityParseError>>()
        + size_of::<Result<&str, Utf8Error>>()
        + size_of::<&[u8]>()
}

pub(super) fn decode_sha256_literal(literal: &[u8]) -> Option<InputIdentity> {
    std::str::from_utf8(literal.get(1..=SHA256_HEX_CHARS)?)
        .ok()?
        .parse()
        .ok()
}

impl<'resources, A: ResourceAdmission + ?Sized, const N: usize, Context: StoredFieldsContext>
    CanonicalStoredMembers<'_, '_, '_, 'resources, A, N, Infallible, Context>
{
    /// Obtains an exact unsigned value in a verified row, if its literal is supported.
    ///
    /// # Errors
    /// The original local admission or projection refusal.
    pub fn read_unsigned_literal(
        &self,
        index: usize,
    ) -> Result<ControlFlow<(), Option<u64>>, SourceError<A::Error, Infallible>> {
        self.read_verified_literal(index, NUMBER_SCRATCH, |bytes| {
            read_canonical_unsigned_value(bytes).map(|(value, _)| value)
        })
    }

    /// Obtains an exact SHA-256 value in a verified row. Other forms return no value.
    ///
    /// # Errors
    /// The original local admission or projection refusal.
    pub fn read_sha256_literal(
        &self,
        index: usize,
    ) -> Result<ControlFlow<(), Option<InputIdentity>>, SourceError<A::Error, Infallible>> {
        let workspace = sha256_literal_decode_workspace() as u64;
        self.read_verified_literal(index, workspace, |bytes| {
            decode_sha256_literal(sha256_literal(bytes)?)
        })
    }

    /// Compact coordinate in the same canonical source as a checked literal.
    #[doc(hidden)]
    #[must_use]
    pub fn passive_sha256_literal_offset(&self, index: usize) -> Option<std::num::NonZeroU16> {
        let admission = self.memory().admission();
        if !self.context.is_canonical()
            || self.document.checkpoint.is_some()
            || !admission.live_memory_admission_is_passive()
            || !admission.local_source_checkpoint_is_inert()
        {
            return None;
        }
        let position = self.positions.get(index)?.value();
        sha256_literal(self.document.bytes.get(position..)?)?;
        std::num::NonZeroU16::new(u16::try_from(position).ok()?)
    }

    /// Reads a canonical digest in a vacant reply on the original workspace.
    ///
    /// # Errors
    /// The original local admission or projection refusal.
    #[doc(hidden)]
    pub fn read_sha256_literal_in<Destination, const TRANSFERRED: bool>(
        &self,
        index: usize,
        reply: &mut MemoryReservation<'_, 'resources, A>,
    ) -> Result<ControlFlow<(), Option<InputIdentity>>, SourceError<A::Error, Infallible>> {
        let same_reply = std::ptr::eq(self.memory(), reply.workspace());
        let vacant_bytes = if same_reply {
            const { StoredInspectionReply::<N>::measurement_vacancy::<Destination, TRANSFERRED>() as u64 }
                .min(reply.retained_bytes())
        } else {
            0
        };
        let checking = size_of::<(
            Option<InputIdentity>,
            Result<ControlFlow<()>, ProjectionError>,
        )>();
        let completing = size_of::<
            Result<ControlFlow<(), Option<InputIdentity>>, SourceError<A::Error, Infallible>>,
        >();
        let selecting = size_of::<(usize, Option<&[u8]>)>();
        let admitting = size_of::<(
            usize,
            Result<(), A::Error>,
            Result<ControlFlow<()>, ProjectionError>,
        )>();
        // A refused grow adds no capacity and the extra space is retired
        // before delivery. The original reply owns both of those phases.
        let minimum = admitting.max(completing) as u64;
        let compact = InputIdentity::hexadecimal_decoding_workspace()
            .max(checking)
            .max(selecting) as u64;
        if !same_reply
            || minimum > vacant_bytes
            || !self.memory().admission().live_memory_admission_is_passive()
            || !self.memory().admission().local_source_checkpoint_is_inert()
        {
            return self.read_verified_literal_in(
                index,
                sha256_literal_decode_workspace() as u64,
                vacant_bytes,
                |bytes| decode_sha256_literal(sha256_literal(bytes)?),
            );
        }
        let ControlFlow::Continue(offset) = self.verified_literal_offset(index)? else {
            return Ok(ControlFlow::Break(()));
        };
        let Some(offset) = offset else {
            return Ok(ControlFlow::Continue(None));
        };
        let additional = compact.saturating_sub(vacant_bytes);
        let admission = reply.grow(additional);
        let checked = projection_checkpoint();
        if let Err(source) = admission {
            if checked.map_err(SourceError::from)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            return Err(SourceError::Admission { offset, source });
        }
        let result = (|| {
            if checked.map_err(SourceError::from)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let literal = self.document.bytes.get(offset..).and_then(sha256_literal);
            let digest = literal.and_then(|literal| {
                InputIdentity::from_hexadecimal_digest(literal.get(1..)?.first_chunk()?)
            });
            Ok(projection_checkpoint()
                .map_err(SourceError::from)?
                .map_continue(|()| digest))
        })();
        let released = reply.shrink(additional);
        debug_assert!(released);
        result
    }

    /// Compares a verified digest to its original key in one read.
    /// A mismatch carries its original identity. Other spellings require typed replay.
    /// The guard binds the original workspace. The caller lends only idle,
    /// already admitted reply storage in that workspace.
    ///
    /// # Errors
    /// The original local admission or projection refusal.
    #[doc(hidden)]
    pub fn compare_sha256_literal_in(
        &self,
        index: usize,
        expected: &[u8; SHA256_HEX_CHARS / 2],
        reply: &MemoryReservation<'_, 'resources, A>,
        reply_bytes: usize,
    ) -> SourceFlow<Option<Result<(), InputIdentity>>, A::Error> {
        let reply_bytes = if std::ptr::eq(self.memory(), reply.workspace()) {
            (reply_bytes as u64).min(reply.retained_bytes())
        } else {
            0
        };
        let comparing = size_of::<&[u8]>() + InputIdentity::hexadecimal_comparison_workspace();
        let decoding = size_of::<Result<InputIdentity, InputIdentityParseError>>()
            + size_of::<Result<&str, Utf8Error>>()
            + size_of::<&[u8]>();
        let scratch = comparing.max(decoding) as u64;
        let ControlFlow::Continue(offset) = self.verified_literal_offset(index)? else {
            return Ok(ControlFlow::Break(()));
        };
        let Some(offset) = offset else {
            return Ok(ControlFlow::Continue(None));
        };
        let comparison = precision_wire_model::checked_workspace_size(
            comparing as u64,
            &[size_of::<(&[u8; SHA256_HEX_CHARS / 2], usize)>()],
        )
        .map_err(SourceError::from)?;
        let account = self.memory().admission();
        let inert = account.local_source_checkpoint_is_inert();
        let projection = size_of::<(bool, Result<ControlFlow<()>, ProjectionError>)>() as u64;
        if comparison.max(projection) <= reply_bytes
            && inert
            && account.live_memory_admission_is_passive()
        {
            let literal = sha256_literal(self.document.tail_at(offset));
            if literal.is_none_or(|literal| sha256_matches_key(literal, expected)) {
                if projection_checkpoint()
                    .map_err(SourceError::from)?
                    .is_break()
                    || projection_checkpoint()
                        .map_err(SourceError::from)?
                        .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                let matched = literal.is_some();
                return Ok(projection_checkpoint()
                    .map_err(SourceError::from)?
                    .map_continue(|()| matched.then_some(Ok(()))));
            }
        }
        let checkpoint_reply = size_of::<bool>()
            + size_of::<Result<ControlFlow<()>, SourceError<A::Error, Infallible>>>();
        let admission = size_of::<(
            bool,
            Result<MemoryReservation<'_, '_, A>, A::Error>,
            Result<ControlFlow<()>, ProjectionError>,
        )>();
        let returning = size_of::<
            Result<
                ControlFlow<(), Option<Result<(), InputIdentity>>>,
                SourceError<A::Error, Infallible>,
            >,
        >();
        let compact = comparison.max(admission.max(checkpoint_reply).max(returning) as u64);
        if compact <= reply_bytes && inert {
            let literal = sha256_literal(self.document.tail_at(offset));
            if let Some(literal) = literal
                && !sha256_matches_key(literal, expected)
            {
                return self.read_verified_literal_at(
                    offset,
                    decoding as u64,
                    reply_bytes,
                    move |_| decode_sha256_literal(literal).map(Err),
                );
            }
            let matched = literal.is_some();
            let admitted = self.memory().reserve(0);
            if projection_checkpoint()
                .map_err(SourceError::from)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            drop(admitted.map_err(|source| SourceError::Admission { offset, source })?);
            return checkpoint(self.document, offset)
                .map(|flow| flow.map_continue(|()| matched.then_some(Ok(()))));
        }
        self.read_verified_literal_at(offset, scratch, reply_bytes, |bytes| {
            let literal = sha256_literal(bytes)?;
            if sha256_matches_key(literal, expected) {
                Some(Ok(()))
            } else {
                decode_sha256_literal(literal).map(Err)
            }
        })
    }

    /// Proves a matching digest using the canonical literal and an idle reply.
    ///
    /// A negative result leaves the ordinary comparison responsible for
    /// selecting the typed refusal. This probe uses only an inert local
    /// checkpoint and the original source's passive account.
    ///
    /// # Errors
    /// The original pending producer-protocol failure.
    #[doc(hidden)]
    pub fn matches_verified_sha256_literal_in<const INDEX: usize>(
        &self,
        expected: &[u8; SHA256_HEX_CHARS / 2],
        reply: &MemoryReservation<'_, 'resources, A>,
        reply_bytes: impl FnOnce() -> usize,
    ) -> Result<ControlFlow<(), bool>, precision_wire_model::ProjectionError> {
        let selection = size_of::<Option<&[u8]>>() + size_of::<&[u8; SHA256_HEX_CHARS / 2]>();
        let comparison = selection + InputIdentity::hexadecimal_comparison_workspace();
        let checkpoint = size_of::<(
            bool,
            Result<ControlFlow<()>, precision_wire_model::ProjectionError>,
        )>();
        let needed = comparison.max(checkpoint);
        let admission = self.memory().admission();
        if !self.context.is_canonical()
            || self.document.checkpoint.is_some()
            || !admission.local_source_checkpoint_is_inert()
            || !admission.live_memory_admission_is_passive()
            || !std::ptr::eq(self.memory(), reply.workspace())
            || reply_bytes() < needed
            || reply.retained_bytes() < needed as u64
        {
            return Ok(ControlFlow::Continue(false));
        }
        let Some(position) = self.positions.get(INDEX) else {
            return Ok(ControlFlow::Continue(false));
        };
        // The inert local source check still has both projection boundaries.
        if projection_checkpoint()?.is_break() || projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let matched = self
            .document
            .bytes
            .get(position.value()..)
            .and_then(sha256_literal)
            .is_some_and(|literal| sha256_matches_key(literal, expected));
        if !matched {
            return Ok(ControlFlow::Continue(false));
        }
        if projection_checkpoint()?.is_break() || projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        Ok(projection_checkpoint()?.map_continue(|()| true))
    }

    /// Obtains the exact values of a fixed unsigned object in a verified row.
    ///
    /// # Errors
    /// The original local admission or projection refusal.
    #[expect(
        clippy::indexing_slicing,
        reason = "the scan reports slots below the number of names"
    )]
    pub fn read_unsigned_object<const M: usize>(
        &self,
        index: usize,
        names: &[&str; M],
    ) -> SourceFlow<Option<[u64; M]>, A::Error> {
        let workspace = checked_workspace_size(
            NUMBER_SCRATCH,
            &[
                size_of::<[u64; M]>(),
                size_of::<[StoredScalar; M]>(),
                size_of::<(&mut [u64; M], &[&str; M])>(),
                size_of::<(&[u8], &[u8], &str, &StoredScalar)>(),
                size_of::<
                    core::iter::Enumerate<
                        core::iter::Zip<
                            core::slice::Iter<'_, &str>,
                            core::slice::Iter<'_, StoredScalar>,
                        >,
                    >,
                >(),
            ],
        )
        .map_err(SourceError::from)?;
        self.read_verified_literal(index, workspace, |bytes| {
            let mut values = [0; M];
            scalar_object_literal(
                bytes,
                names,
                &[StoredScalar::UnsignedNumber; M],
                |slot, value| {
                    values[slot] = value;
                },
            )?;
            Some(values)
        })
    }

    /// Fills the declared unsigned members of a verified object in order.
    ///
    /// Validates the whole literal and checks the original account before delivering any
    /// value. Returns `false` without modifying any destination when the exact spelling is
    /// unsupported. The caller admits the destination fields and their references.
    ///
    /// # Errors
    /// Original local admission or projection refusal.
    #[expect(
        clippy::indexing_slicing,
        reason = "the scan reports slots below the number of names"
    )]
    pub fn fill_verified_unsigned_object<const M: usize>(
        &self,
        index: usize,
        names: &[&str; M],
        destination: &mut [&mut u64; M],
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        self.fill_verified_unsigned_with(index, names, move |slot, value| {
            *destination[slot] = value;
        })
    }

    /// Fills one admitted contiguous destination from a verified unsigned object.
    ///
    /// An unsupported spelling leaves every destination element intact.
    ///
    /// # Errors
    /// Original local admission or projection refusal.
    #[expect(
        clippy::indexing_slicing,
        reason = "the scan reports slots below the number of names"
    )]
    pub fn fill_verified_unsigned_values<const M: usize>(
        &self,
        index: usize,
        names: &[&str; M],
        destination: &mut [u64; M],
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        self.fill_verified_unsigned_with(index, names, move |slot, value| {
            destination[slot] = value;
        })
    }

    fn fill_verified_unsigned_with<const M: usize>(
        &self,
        index: usize,
        names: &[&str; M],
        write: impl FnMut(usize, u64),
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        let ControlFlow::Continue(offset) = self.verified_literal_offset(index)? else {
            return Ok(ControlFlow::Break(()));
        };
        let Some(offset) = offset else {
            return Ok(ControlFlow::Continue(false));
        };
        let destination_ref = size_of_val(&write);
        let scanning = checked_workspace_size(
            NUMBER_SCRATCH,
            &[
                size_of::<(&[u8], &[&str; M], usize, usize, &str)>(),
                destination_ref,
                size_of::<(Option<()>, bool)>(),
            ],
        )
        .map_err(SourceError::from)?;
        let checking = checked_workspace_size(
            0,
            &[
                size_of::<(&[u8], &[&str; M])>(),
                destination_ref,
                size_of::<bool>(),
                size_of::<Result<ControlFlow<()>, SourceError<A::Error, Infallible>>>(),
            ],
        )
        .map_err(SourceError::from)?;
        let setup = checked_workspace_size(
            0,
            &[
                destination_ref,
                size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>(),
            ],
        )
        .map_err(SourceError::from)?;
        let workspace = checked_workspace_size(
            scanning.max(checking),
            &[size_of::<MemoryReservation<'_, '_, A>>()],
        )
        .map_err(SourceError::from)?
        .max(setup);
        let frame = self.memory().reserve(workspace);
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame.map_err(|source| SourceError::Admission { offset, source })?;
        let exact =
            scan_unsigned_members(self.document.tail_at(offset), names, |_, _| {}).is_some();
        if checkpoint(self.document, offset)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if exact {
            // The original document and names are immutable during both scans.
            let replayed = scan_unsigned_members(self.document.tail_at(offset), names, write);
            debug_assert!(replayed.is_some());
        }
        Ok(ControlFlow::Continue(exact))
    }

    fn read_verified_literal<Value>(
        &self,
        index: usize,
        scratch_bytes: u64,
        read: impl FnOnce(&[u8]) -> Option<Value>,
    ) -> Result<ControlFlow<(), Option<Value>>, SourceError<A::Error, Infallible>> {
        self.read_verified_literal_in(index, scratch_bytes, 0, read)
    }

    fn read_verified_literal_in<Value>(
        &self,
        index: usize,
        scratch_bytes: u64,
        reply_bytes: u64,
        read: impl FnOnce(&[u8]) -> Option<Value>,
    ) -> Result<ControlFlow<(), Option<Value>>, SourceError<A::Error, Infallible>> {
        let ControlFlow::Continue(offset) = self.verified_literal_offset(index)? else {
            return Ok(ControlFlow::Break(()));
        };
        let Some(offset) = offset else {
            return Ok(ControlFlow::Continue(None));
        };
        self.read_verified_literal_at(offset, scratch_bytes, reply_bytes, read)
    }

    fn read_verified_literal_at<Value>(
        &self,
        offset: usize,
        scratch_bytes: u64,
        reply_bytes: u64,
        read: impl FnOnce(&[u8]) -> Option<Value>,
    ) -> Result<ControlFlow<(), Option<Value>>, SourceError<A::Error, Infallible>> {
        let read_bytes = size_of_val(&read);
        let value_bytes = size_of::<Option<Value>>();
        let decoding = checked_workspace_size(
            scratch_bytes,
            &[value_bytes, size_of::<&[u8]>(), read_bytes],
        )
        .map_err(SourceError::from)?;
        let checking = checked_workspace_size(
            0,
            &[
                value_bytes,
                size_of::<Result<ControlFlow<()>, SourceError<A::Error, Infallible>>>(),
            ],
        )
        .map_err(SourceError::from)?;
        let returning = size_of::<
            Result<ControlFlow<(), Option<Value>>, SourceError<A::Error, Infallible>>,
        >() as u64;
        let setup = checked_workspace_size(
            0,
            &[
                read_bytes,
                size_of::<Result<MemoryReservation<'_, '_, A>, A::Error>>(),
            ],
        )
        .map_err(SourceError::from)?;
        let workspace = checked_workspace_size(
            decoding.max(checking).max(returning),
            &[size_of::<MemoryReservation<'_, '_, A>>()],
        )
        .map_err(SourceError::from)?
        .max(setup);
        let frame = self.memory().reserve(workspace.saturating_sub(reply_bytes));
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame.map_err(|source| SourceError::Admission { offset, source })?;
        let value = read(self.document.tail_at(offset));
        match checkpoint(self.document, offset)? {
            ControlFlow::Continue(()) => Ok(ControlFlow::Continue(value)),
            ControlFlow::Break(()) => Ok(ControlFlow::Break(())),
        }
    }

    fn verified_literal_offset(
        &self,
        index: usize,
    ) -> Result<ControlFlow<(), Option<usize>>, SourceError<A::Error, Infallible>> {
        if !self.context.is_canonical() || self.document.checkpoint.is_some() {
            return Ok(ControlFlow::Continue(None));
        }
        let Some(position) = self.positions.get(index) else {
            return Ok(ControlFlow::Continue(None));
        };
        let offset = position.value();
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let support = self.memory().admission().local_source_checkpoint();
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let Some(support) = support else {
            return Ok(ControlFlow::Continue(None));
        };
        support.map_err(|source| SourceError::Admission { offset, source })?;
        Ok(ControlFlow::Continue(Some(offset)))
    }
}

impl<'workspace, 'resources, A: ResourceAdmission + ?Sized, const N: usize>
    CanonicalStoredMembers<'_, '_, 'workspace, 'resources, A, N>
{
    /// Checks whether the member is an array of strings within the buffered depth limit.
    ///
    /// This predicate selects a layout. The strings still require their declared models.
    ///
    /// # Errors
    /// Original source or admission refusal while inspecting the array.
    pub fn is_text_array(
        &self,
        index: usize,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        if self.context.depth().saturating_add(1) >= BUFFERED_RECURSION_LIMIT {
            return Ok(ControlFlow::Continue(false));
        }
        let Some(position) = self.positions.get(index) else {
            return Ok(ControlFlow::Continue(false));
        };
        let offset = position.value();
        if checkpoint(self.document, offset)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if self.document.bytes.get(offset) != Some(&b'[') {
            return Ok(ControlFlow::Continue(false));
        }
        let bytes = checked_workspace_size(
            0,
            &[
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<SourceEvent<'_>>(),
                size_of::<Option<SourceError<A::Error, Infallible>>>(),
                size_of::<Result<std::ops::Range<usize>, SourceError<A::Error, Infallible>>>(),
                size_of::<(
                    &Self,
                    &mut bool,
                    &mut Option<SourceError<A::Error, Infallible>>,
                )>(),
            ],
        )
        .map_err(SourceError::from)?;
        let frame = self.memory().reserve(bytes);
        if projection_checkpoint()
            .map_err(SourceError::from)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let _frame = frame.map_err(|source| SourceError::Admission { offset, source })?;
        let mut matched = true;
        let mut failure = None;
        let scanned = visit_source(
            self.document.bytes,
            self.memory(),
            SourceMode::Subvalue { offset },
            &mut |event| {
                match checkpoint(self.document, event.span.start) {
                    Ok(ControlFlow::Continue(())) => {}
                    Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                    Err(source) => {
                        failure = Some(source);
                        return Ok(ControlFlow::Break(()));
                    }
                }
                if event.depth == 1 && !matches!(event.token, Token::String(_) | Token::Comma) {
                    matched = false;
                    return Ok(ControlFlow::Break(()));
                }
                Ok::<_, Infallible>(ControlFlow::Continue(()))
            },
        );
        if let Some(source) = failure {
            return Err(source);
        }
        match scanned {
            Ok(_) | Err(SourceError::Stopped { .. }) if !matched => {
                Ok(checkpoint(self.document, offset)?.map_continue(|()| false))
            }
            Ok(_) => Ok(checkpoint(self.document, offset)?.map_continue(|()| true)),
            Err(SourceError::Stopped { .. }) => Ok(ControlFlow::Break(())),
            Err(source) => Err(source),
        }
    }

    /// Uses the existing typed model for a member, optionally emitting its canonical value.
    ///
    /// # Errors
    /// Original source, model or sink refusal.
    pub fn project_field<Model: SourceModel>(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, Model::Error> {
        self.replay::<Model, EmissionError>(index, &mut |_, value| emit_value(&mut emission, value))
    }

    /// Projects a canonical safe unsigned JSON number or applies the normal u64 model.
    ///
    /// # Errors
    /// Original source, admission, scalar or emission refusal.
    pub fn project_unsigned_number(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, <u64 as SourceModel>::Error> {
        if let Some(span) = self
            .positions
            .proved_literal(index, ProvedLiteral::Unsigned)
        {
            return self.project_proved_literal(span, emission);
        }
        if let Some(projected) = self.project_literal(
            index,
            reborrow_emission(&mut emission),
            NUMBER_SCRATCH,
            read_canonical_unsigned_number,
        )? {
            return Ok(Some(projected));
        }
        self.project_field::<u64>(index, emission)
    }

    /// Projects a canonical JSON number in the u32 domain.
    ///
    /// # Errors
    /// Original source, admission, number or emission refusal.
    pub fn project_u32_number(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, <u32 as SourceModel>::Error> {
        if let Some(projected) = self.project_local_literal(
            index,
            reborrow_emission(&mut emission),
            NUMBER_SCRATCH,
            u32_literal,
        )? {
            return Ok(Some(projected));
        }
        self.project_field::<u32>(index, emission)
    }

    /// Projects either canonical image-stage spelling under the current document account.
    ///
    /// # Errors
    /// Original source, admission, stage or emission refusal.
    pub fn project_image_stage(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, <ImageStage as SourceModel>::Error> {
        let workspace = size_of::<std::array::IntoIter<&[u8], 2>>() as u64;
        if let Some(projected) = self.project_local_literal(
            index,
            reborrow_emission(&mut emission),
            workspace,
            |source| {
                [
                    br#""file_image""#.as_slice(),
                    br#""runtime_image""#.as_slice(),
                ]
                .into_iter()
                .find_map(|name| source.get(..name.len()).filter(|head| *head == name))
            },
        )? {
            return Ok(Some(projected));
        }
        self.project_field::<ImageStage>(index, emission)
    }

    /// Projects unescaped canonical bounded text or applies its original text model.
    ///
    /// # Errors
    /// Original source, admission, text or emission refusal.
    pub fn project_bounded_text<K: TextKind>(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, BoundedTextSourceError> {
        if let Some(projected) = self.project_literal(
            index,
            reborrow_emission(&mut emission),
            TEXT_SCRATCH,
            bounded_text_literal::<K>,
        )? {
            return Ok(Some(projected));
        }
        self.project_field::<BoundedText<K>>(index, emission)
    }

    pub(super) fn validate_bounded_text_with_reply<K: TextKind>(
        &self,
        index: usize,
        reply_bytes: usize,
        frame: &mut MemoryReservation<'_, '_, A>,
    ) -> Projected<A::Error, BoundedTextSourceError> {
        if !std::ptr::eq(frame.workspace(), self.memory())
            || !frame
                .workspace()
                .admission()
                .shares_live_and_source_admission()
            || frame.retained_bytes() < reply_bytes as u64
        {
            return self.project_bounded_text::<K>(index, None);
        }
        let projected = self
            .project_literal_with(
                index,
                TEXT_SCRATCH,
                bounded_text_literal::<K>,
                |_| Ok(()),
                Some((frame, reply_bytes)),
            )
            .map_err(|cause| cause.map_domain(|never| match never {}))?;
        if let Some(projected) = projected {
            return Ok(Some(projected));
        }
        self.project_field::<BoundedText<K>>(index, None)
    }

    /// Projects a canonical optional bounded string through its declared text model.
    ///
    /// # Errors
    /// Original source, admission, text or emission refusal.
    pub fn project_optional_bounded_text<K: TextKind>(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, <Option<BoundedText<K>> as SourceModel>::Error> {
        if let Some(projected) = self.project_local_literal(
            index,
            reborrow_emission(&mut emission),
            TEXT_SCRATCH,
            |source| {
                if source.starts_with(b"null") {
                    source.get(..b"null".len())
                } else {
                    bounded_text_literal::<K>(source)
                }
            },
        )? {
            return Ok(Some(projected));
        }
        self.project_field::<Option<BoundedText<K>>>(index, emission)
    }

    /// Projects an input identity through its exact canonical spelling or its checked model.
    ///
    /// # Errors
    /// Original source, admission, digest or emission refusal.
    pub fn project_input_identity(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, <InputIdentity as SourceModel>::Error> {
        if let Some(projected) =
            self.project_local_sha256_literal(index, reborrow_emission(&mut emission))?
        {
            return Ok(Some(projected));
        }
        self.project_field::<InputIdentity>(index, emission)
    }

    /// Recognizes the exact SHA-256 spelling of a declared digest member under local source admission.
    /// Declared wrappers apply their own typed model when this returns `None`.
    ///
    /// # Errors
    /// Original source, admission or emission refusal.
    pub fn project_local_sha256_literal<Domain: Error + 'static>(
        &self,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, Domain> {
        self.project_local_literal(index, emission, 0, sha256_literal)
    }

    /// Projects the exact JSON spelling of a SHA-256 identity or an allowed null.
    /// A different spelling returns `None` so the caller can apply its typed model.
    ///
    /// # Errors
    /// Original source, admission or sink refusal.
    pub fn project_sha256_literal<Domain: Error + 'static>(
        &self,
        index: usize,
        nullable: bool,
        emission: Emission<'_>,
    ) -> Projected<A::Error, Domain> {
        if let Some(span) = self
            .positions
            .proved_literal(index, ProvedLiteral::Sha256 { nullable })
        {
            return self.project_proved_literal(span, emission);
        }
        self.project_literal(index, emission, 0, |source| {
            if nullable && source.starts_with(b"null") {
                source.get(..b"null".len())
            } else {
                sha256_literal(source)
            }
        })
    }

    /// Delivers the same literal checkpoints from an already proved original span.
    fn project_proved_literal<Domain: Error + 'static>(
        &self,
        (origin, length): (NonZeroU16, u8),
        emission: Emission<'_>,
    ) -> Projected<A::Error, Domain> {
        let source_error = |source| ModelSourceError::Source { source };
        if checkpoint_proved_literal(|| {
            source_checkpoint_at::<A, Infallible>(self.memory(), move || {
                usize::from(origin.get()) - 1
            })
        })
        .map_err(source_error)?
        .is_break()
        {
            return Ok(Some(Projection::Stopped));
        }
        if let Some((_, sink)) = emission {
            let offset = usize::from(origin.get()) - 1;
            let literal = self
                .document
                .tail_at(offset)
                .split_at(usize::from(length))
                .0;
            sink.accept(literal)
                .map_err(|source| ModelSourceError::Visitor { source })?;
        }
        Ok(Some(
            source_checkpoint_at::<A, Infallible>(self.memory(), move || {
                usize::from(origin.get()) - 1
            })
            .map_err(source_error)?
            .into(),
        ))
    }

    /// Projects a known complete canonical object value of the member's declared model.
    /// A different shape returns `None` before emission.
    ///
    /// # Errors
    /// Original source, admission or sink refusal.
    pub fn project_object_literal<Domain: Error + 'static>(
        &self,
        index: usize,
        literal: &'static [u8],
        emission: Emission<'_>,
    ) -> Projected<A::Error, Domain> {
        self.project_literal(index, emission, 0, |source| {
            source.get(..literal.len()).filter(|value| {
                *value == literal && literal.first() == Some(&b'{') && literal.last() == Some(&b'}')
            })
        })
    }

    pub(super) fn project_local_literal<Domain: Error + 'static>(
        &self,
        index: usize,
        emission: Emission<'_>,
        workspace: u64,
        literal: impl for<'bytes> FnOnce(&'bytes [u8]) -> Option<&'bytes [u8]>,
    ) -> Projected<A::Error, Domain> {
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let source_error = |source| ModelSourceError::Source { source };
        if projection_checkpoint()
            .map_err(SourceError::from)
            .map_err(source_error)?
            .is_break()
        {
            return Ok(Some(Projection::Stopped));
        }
        let support = self.memory().admission().local_source_checkpoint();
        if projection_checkpoint()
            .map_err(SourceError::from)
            .map_err(source_error)?
            .is_break()
        {
            return Ok(Some(Projection::Stopped));
        }
        let Some(checked) = support else {
            return Ok(None);
        };
        checked.map_err(|source| {
            source_error(SourceError::Admission {
                offset: position.value(),
                source,
            })
        })?;
        self.project_literal(index, emission, workspace, literal)
    }

    fn project_literal<Domain: Error + 'static>(
        &self,
        index: usize,
        emission: Emission<'_>,
        scratch_bytes: u64,
        literal: impl for<'bytes> FnOnce(&'bytes [u8]) -> Option<&'bytes [u8]>,
    ) -> Projected<A::Error, Domain> {
        let projected = match emission {
            Some((_, sink)) => self.project_literal_with(
                index,
                scratch_bytes,
                literal,
                |bytes| sink.accept(bytes),
                None,
            ),
            None => self.project_literal_with(index, scratch_bytes, literal, |_| Ok(()), None),
        };
        projected.map_err(|cause| cause.map_domain(|never| match never {}))
    }

    fn project_literal_with(
        &self,
        index: usize,
        scratch_bytes: u64,
        literal: impl for<'bytes> FnOnce(&'bytes [u8]) -> Option<&'bytes [u8]>,
        emit: impl FnOnce(&[u8]) -> Result<(), EmissionError>,
        pending: Option<(&mut MemoryReservation<'_, '_, A>, usize)>,
    ) -> Projected<A::Error, Infallible> {
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let offset = position.value();
        let source_error = |source| ModelSourceError::Source { source };
        if checkpoint(self.document, offset)
            .map_err(source_error)?
            .is_break()
        {
            return Ok(Some(Projection::Stopped));
        }
        // The scanner retires its input state before the provider checkpoint.
        // The proved slice stays live until the checkpoint admits delivery.
        let scanning = checked_workspace_size(
            scratch_bytes,
            &[
                size_of::<Option<&[u8]>>(),
                size_of::<std::slice::Iter<'_, u8>>(),
                size_of_val(&literal),
            ],
        )
        .map_err(SourceError::from)
        .map_err(source_error)?;
        let checkpointing =
            (size_of::<Option<&[u8]>>() + checkpoint_reply_bytes::<A, Infallible>()) as u64;
        let emitting = (size_of::<&[u8]>() + size_of::<Result<(), EmissionError>>()) as u64;
        let returning = size_of::<Projected<A::Error, Infallible>>() as u64;
        let guard = if pending.is_some() {
            size_of::<BorrowedMemberFrame<'_, '_, '_, A>>()
        } else {
            size_of::<MemoryReservation<'_, '_, A>>()
        };
        let bytes = checked_workspace_size(
            scanning.max(checkpointing).max(emitting).max(returning),
            &[size_of::<(&Self, usize)>(), size_of_val(&emit), guard],
        )
        .map_err(SourceError::from)
        .map_err(source_error)?;
        let project = |admission: Result<(), A::Error>| {
            if projection_checkpoint()
                .map_err(SourceError::from)
                .map_err(source_error)?
                .is_break()
            {
                return Ok(Some(Projection::Stopped));
            }
            admission.map_err(|source| source_error(SourceError::Admission { offset, source }))?;
            let source = self.document.tail_at(offset);
            let literal = literal(source);
            if checkpoint(self.document, offset)
                .map_err(source_error)?
                .is_break()
            {
                return Ok(Some(Projection::Stopped));
            }
            let Some(literal) = literal else {
                return Ok(None);
            };
            emit(literal).map_err(|source| ModelSourceError::Visitor { source })?;
            Ok(Some(
                checkpoint(self.document, offset)
                    .map_err(source_error)?
                    .into(),
            ))
        };
        if let Some((frame, reply_bytes)) = pending {
            let retained_before = frame.retained_bytes();
            let lease = BorrowedMemberFrame {
                frame,
                retained_before,
            };
            let additional = bytes.saturating_sub(reply_bytes as u64);
            let admission = if additional != 0 {
                lease.frame.grow(additional)
            } else {
                Ok(())
            };
            return project(admission);
        }
        match self.memory().reserve(bytes) {
            Ok(_frame) => project(Ok(())),
            Err(cause) => project(Err(cause)),
        }
    }

    /// Projects a canonical resource map or obtains the ordinary bound model's result.
    ///
    /// # Errors
    /// Original source, resource-member or sink refusal.
    pub fn project_identity_bounds(
        &self,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, <IdentityBounds as SourceModel>::Error> {
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let offset = position.value();
        let source_error = |source| ModelSourceError::Source { source };
        let proven = open_resource_prefix(
            self.document.tail_at(offset),
            self.memory(),
            offset,
            |offset| checkpoint(self.document, offset),
        )
        .map_err(source_error)?;
        match proven {
            ControlFlow::Break(()) => Ok(Some(Projection::Stopped)),
            ControlFlow::Continue(None) => self.project_field::<IdentityBounds>(index, emission),
            ControlFlow::Continue(Some(proof)) => {
                if let Some((_, sink)) = emission {
                    sink.accept(proof.bytes())
                        .map_err(|source| ModelSourceError::Visitor { source })?;
                }
                Ok(Some(
                    checkpoint(self.document, offset)
                        .map_err(source_error)?
                        .into(),
                ))
            }
        }
    }

    pub(super) fn validate_identity_bounds_with_reply(
        &self,
        index: usize,
        reply_bytes: usize,
        frame: &mut MemoryReservation<'workspace, 'resources, A>,
    ) -> Projected<A::Error, <IdentityBounds as SourceModel>::Error> {
        if !frame
            .workspace()
            .admission()
            .shares_live_and_source_admission()
        {
            return self.project_identity_bounds(index, None);
        }
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let offset = position.value();
        let bytes = self.document.tail_at(offset);
        let source_failure = |source| ModelSourceError::Source { source };
        let ControlFlow::Continue(supported) =
            prepare_prefix(bytes, self.memory(), offset).map_err(source_failure)?
        else {
            return Ok(Some(Projection::Stopped));
        };
        if !supported {
            return self.project_field::<IdentityBounds>(index, None);
        }

        let document = self.document;
        let check = move |position| checkpoint(document, position);
        let work = checked_workspace_size(
            prefix_workspace::<A>(size_of_val(&check)).map_err(source_error)?,
            &[
                size_of::<BorrowedMemberFrame<'_, '_, '_, A>>(),
                size_of::<(&Self, usize)>(),
            ],
        )
        .map_err(source_error)?;
        let retained_before = frame.retained_bytes();
        let borrowed = BorrowedMemberFrame {
            frame,
            retained_before,
        };
        let additional = work.saturating_sub(reply_bytes as u64);
        let admitted = if additional == 0 {
            Ok(())
        } else {
            borrowed.frame.grow(additional)
        };
        if projection_checkpoint().map_err(source_error)?.is_break() {
            return Ok(Some(Projection::Stopped));
        }
        admitted.map_err(|source| source_failure(SourceError::Admission { offset, source }))?;
        let verified = validate_prefix::<A>(bytes, offset, check).map_err(source_failure)?;
        match verified {
            ControlFlow::Break(()) => Ok(Some(Projection::Stopped)),
            ControlFlow::Continue(false) => {
                drop(borrowed);
                self.project_field::<IdentityBounds>(index, None)
            }
            ControlFlow::Continue(true) => Ok(Some(
                checkpoint(self.document, offset)
                    .map_err(source_failure)?
                    .into(),
            )),
        }
    }

    /// Projects a declared object member in its original document, using the ordinary model for
    /// any other layout. An emission writes the value and omits its enclosing member name.
    ///
    /// # Errors
    /// Original source, model or sink refusal.
    pub fn project_object<Root: StoredObjectModel<M>, const M: usize>(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, Root::Error> {
        if let Some(projected) = self.project_declared_object::<Root, M>(index, &mut emission)? {
            return Ok(Some(projected));
        }
        self.project_field::<Root>(index, emission)
    }

    /// Projects either declared layout, falling back to the complete model for other layouts.
    ///
    /// # Errors
    /// Original source, model or sink refusal.
    pub fn project_object_with_alternative<Root, const FIRST: usize, const SECOND: usize>(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, Root::Error>
    where
        Root: StoredObjectModel<FIRST> + StoredObjectModel<SECOND>,
    {
        if let Some(projected) =
            self.project_declared_object::<Root, FIRST>(index, &mut emission)?
        {
            return Ok(Some(projected));
        }
        self.project_object::<Root, SECOND>(index, emission)
    }

    /// Projects a present optional object independently when its layout matches the declaration.
    ///
    /// An exact null needs no object projection. Other layouts use the complete optional
    /// model. Present objects preserve the optional model's domain error layer.
    ///
    /// # Errors
    /// Original source, model or sink refusal.
    pub fn project_optional_object<Root: StoredObjectModel<M>, const M: usize>(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, ModelProjectionError<Root::Error>> {
        if self.is_null(index) == Some(true) {
            if let Some(span) = self.positions.proved_literal(index, ProvedLiteral::Null) {
                return self.project_proved_literal(span, emission);
            }
            return self.project_literal(index, emission, 0, |source| source.get(..4));
        }
        let projected = self
            .project_declared_object::<Root, M>(index, &mut emission)
            .map_err(|failure| {
                failure.map_domain(|source| ModelProjectionError::Domain { source })
            })?;
        match projected {
            Some(projection) => Ok(Some(projection)),
            None => self.project_field::<Option<Root>>(index, emission),
        }
    }

    pub(super) fn project_declared_object<Root: StoredObjectModel<M>, const M: usize>(
        &self,
        index: usize,
        emission: &mut Emission<'_>,
    ) -> Projected<A::Error, Root::Error> {
        self.project_declared_object_with_reply::<Root, M>(index, emission, 0)
    }

    pub(super) fn validate_object_with_reply<Root: StoredObjectModel<M>, const M: usize>(
        &self,
        index: impl Fn() -> usize,
        reply_bytes: usize,
        frame: &mut MemoryReservation<'workspace, 'resources, A>,
    ) -> Projected<A::Error, Root::Error> {
        let selected = if Root::FIXED_SCALARS.is_none()
            && Root::MEMBER_LITERALS.is_none()
            && size_of::<Projected<A::Error, Root::Error>>() <= reply_bytes
            && frame
                .workspace()
                .admission()
                .shares_live_and_source_admission()
            && let Some(offset) = self.declared_object_offset::<Root, M>(index())
        {
            if CompactStoredPositions::<M>::supports_extent(self.document.bytes.len()) {
                self.validate_selected_members::<Root, CompactStoredPositions<M>, M>(
                    offset,
                    reply_bytes,
                    frame,
                )
            } else {
                self.validate_selected_members::<Root, super::StoredPositions<M>, M>(
                    offset,
                    reply_bytes,
                    frame,
                )
            }
        } else {
            self.project_declared_object_with_reply::<Root, M>(index(), &mut None, reply_bytes)
        }?;
        match selected {
            Some(projected) => Ok(Some(projected)),
            None => self.project_field::<Root>(index(), None),
        }
    }

    fn declared_object_offset<Root: StoredObjectModel<M>, const M: usize>(
        &self,
        index: usize,
    ) -> Option<usize> {
        let offset = self.positions.get(index)?.value();
        let ordered = || super::in_canonical_order(&Root::MEMBERS);
        (self.document.bytes.get(offset) == Some(&b'{') && ordered()).then_some(offset)
    }

    fn project_declared_object_with_reply<Root: StoredObjectModel<M>, const M: usize>(
        &self,
        index: usize,
        emission: &mut Emission<'_>,
        reply_bytes: usize,
    ) -> Projected<A::Error, Root::Error> {
        let Some(offset) = self.declared_object_offset::<Root, M>(index) else {
            return Ok(None);
        };
        if let Some(scalars) = Root::FIXED_SCALARS {
            if let Some(span) = self
                .positions
                .proved_scalar_object(index, &Root::MEMBERS, scalars)
            {
                return self.project_proved_literal(span, reborrow_emission(emission));
            }
            let scratch = checked_workspace_size(
                NUMBER_SCRATCH,
                &[
                    size_of::<
                        core::iter::Enumerate<
                            core::iter::Zip<
                                core::slice::Iter<'_, &str>,
                                core::slice::Iter<'_, StoredScalar>,
                            >,
                        >,
                    >(),
                    size_of::<(&[u8], &[u8], &str, &StoredScalar)>(),
                    size_of::<Option<&[u8]>>(),
                ],
            )
            .map_err(source_error)?;
            if let Some(projection) =
                self.project_literal(index, reborrow_emission(emission), scratch, |source| {
                    scalar_object_literal(source, &Root::MEMBERS, scalars, |_, _| {})
                })?
            {
                return Ok(Some(projection));
            }
        }
        if self.document.checkpoint.is_none()
            && let Some(literals) = Root::MEMBER_LITERALS
            && self
                .document
                .tail_at(offset)
                .starts_with(Root::MEMBER_LITERAL_PREFIX)
            && let Some(projection) = self.project_local_literal(
                index,
                reborrow_emission(emission),
                object_workspace(literals),
                |source| {
                    let tail = object_tail::<Root, M>(source)?;
                    source.get(..source.len() - tail.len())
                },
            )?
        {
            return Ok(Some(projection));
        }
        if CompactStoredPositions::<M>::supports_extent(self.document.bytes.len()) {
            self.project_selected_members::<Root, CompactStoredPositions<M>, M>(
                offset,
                emission,
                reply_bytes,
            )
        } else {
            self.project_selected_members::<Root, super::StoredPositions<M>, M>(
                offset,
                emission,
                reply_bytes,
            )
        }
    }

    fn validate_selected_members<Root, Positions, const M: usize>(
        &self,
        offset: usize,
        reply_bytes: usize,
        frame: &mut MemoryReservation<'workspace, 'resources, A>,
    ) -> Projected<A::Error, Root::Error>
    where
        Root: StoredObjectModel<M>,
        Positions: FieldwisePositions<M>,
    {
        let observed_end = self
            .positions
            .proved_declared_member_end(offset, &Root::MEMBERS);
        validate_selected_members_in::<A, Root, Positions, M>(
            (self.document, || self.context.depth() + 1),
            (offset, observed_end, false, 0),
            reply_bytes,
            frame,
        )
    }

    fn project_selected_members<Root, Positions, const M: usize>(
        &self,
        offset: usize,
        emission: &mut Emission<'_>,
        reply_bytes: usize,
    ) -> Projected<A::Error, Root::Error>
    where
        Root: StoredObjectModel<M>,
        Positions: FieldwisePositions<M>,
    {
        let (_, temporary) = selected_member_preparation::<A>(reply_bytes).map_err(source_error)?;
        let bytes = checked_workspace_size(
            temporary,
            &[
                size_of::<Positions>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<Emission<'_>>(),
            ],
        )
        .map_err(source_error)?;
        let ControlFlow::Continue(mut frame) = self.project_frame(offset, bytes)? else {
            return Ok(Some(Projection::Stopped));
        };
        let observed_end = self
            .positions
            .proved_declared_member_end(offset, &Root::MEMBERS);
        project_selected_members_in::<A, Root, Positions, M>(
            (self.document, || self.context.depth() + 1),
            (offset, observed_end, false),
            reply_bytes,
            Some(emission),
            0,
            &mut frame,
        )
    }

    /// Projects an ordered array with each element model reopened at its original depth.
    ///
    /// The array admits only the current element. An emission writes the value and omits its
    /// enclosing member name. Non-array sources use the complete sequence model's shape check.
    ///
    /// # Errors
    /// Original source, indexed model or sink refusal.
    pub fn project_sequence<Element: SourceModel>(
        &self,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, SequenceModelError<Element::Error>> {
        self.project_sequence_with::<Element>(index, emission, |element, output, _| {
            element.project_field::<Element>(0, reborrow_emission(output))
        })
    }

    pub(super) fn project_byte_sequence(
        &self,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, SequenceModelError<ScalarSourceError>> {
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let offset = position.value();
        if self.document.bytes.get(offset) != Some(&b'[') {
            return self.project_field::<Vec<u8>>(index, emission);
        }
        let frame = checked_workspace_size(
            0,
            &[
                size_of::<RefCell<Option<SourceError<A::Error, Infallible>>>>(),
                size_of::<ModelOperation<'_, '_, '_, ScalarSourceError>>(),
                size_of::<Result<ControlFlow<(), u8>, ScalarSourceError>>(),
                size_of::<Projected<A::Error, SequenceModelError<ScalarSourceError>>>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
            ],
        )
        .map_err(source_error)?;
        let ControlFlow::Continue(_frame) = self.project_frame(offset, frame)? else {
            return Ok(Some(Projection::Stopped));
        };
        let failure = RefCell::new(None);
        let ControlFlow::Continue(account) =
            ChargedPass::new(self.memory(), offset, &failure, None, None)
                .map_err(|source| ModelSourceError::Source { source })?
        else {
            return Ok(Some(Projection::Stopped));
        };
        let ControlFlow::Continue(context) =
            SourcePassContext::new(&account, self.memory(), offset)
                .map_err(|source| ModelSourceError::Source { source })?
        else {
            return Ok(Some(Projection::Stopped));
        };
        let operation = ModelOperation::raw(&context.context);
        let projected =
            self.project_sequence_with::<u8>(index, emission, |element, output, event| {
                let Token::Number(number) = &event.token else {
                    return element.project_field::<u8>(0, reborrow_emission(output));
                };
                let spelling = number.source();
                let ControlFlow::Continue(_) =
                    u8::construct_direct(&operation, SourceNode::Number(spelling))
                        .map_err(|source| ModelSourceError::Domain { source })?
                else {
                    return Ok(Some(Projection::Stopped));
                };
                if let Some((_, sink)) = output {
                    // JSON grammar rules out signs and leading zeroes for the admitted unsigned
                    // spellings. The byte model rejects negative zero, fractions, and exponents.
                    sink.accept(spelling.as_bytes())
                        .map_err(|source| ModelSourceError::Visitor { source })?;
                }
                Ok(Some(projection_checkpoint().map_err(source_error)?.into()))
            });
        let failure = failure.borrow_mut().take();
        match failure {
            Some(source) => Err(ModelSourceError::Source { source }),
            None => projected,
        }
    }

    pub(super) fn project_sequence_with<Element: SourceModel>(
        &self,
        index: usize,
        mut emission: Emission<'_>,
        mut project: impl FnMut(
            &CanonicalStoredMembers<'_, '_, '_, '_, A, 1>,
            &mut Emission<'_>,
            &SourceEvent<'_>,
        ) -> Projected<A::Error, Element::Error>,
    ) -> Projected<A::Error, SequenceModelError<Element::Error>> {
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let offset = position.value();
        if self.sequence_stopped::<Element>(offset)? {
            return Ok(Some(Projection::Stopped));
        }
        if self.document.bytes.get(offset) != Some(&b'[') {
            return self.replay::<Vec<Element>, EmissionError>(index, &mut |_, value| {
                emit_value(&mut emission, value)
            });
        }
        let bytes =
            Self::sequence_workspace::<Element>(size_of_val(&project)).map_err(source_error)?;
        let ControlFlow::Continue(_frame) = self.project_frame(offset, bytes)? else {
            return Ok(Some(Projection::Stopped));
        };
        let mut ordinal = 0;
        let mut failure = None;
        if let Some((_, sink)) = emission.as_mut() {
            sink.accept(b"[")
                .map_err(|source| ModelSourceError::Visitor { source })?;
            if self.sequence_stopped::<Element>(offset)? {
                return Ok(Some(Projection::Stopped));
            }
        }
        let walked = visit_source(
            self.document.bytes,
            self.memory(),
            SourceMode::Subvalue { offset },
            &mut |event| {
                let step = (|| {
                    if self.sequence_stopped::<Element>(event.span.start)? {
                        return Ok(Projection::Stopped);
                    }
                    if !starts_sequence_element(&event) {
                        return Ok(Projection::Completed);
                    }
                    if let Some((_, sink)) = emission.as_mut()
                        && ordinal > 0
                    {
                        sink.accept(b",")
                            .map_err(|source| ModelSourceError::Visitor { source })?;
                        if self.sequence_stopped::<Element>(event.span.start)? {
                            return Ok(Projection::Stopped);
                        }
                    }
                    let element = CanonicalStoredMembers {
                        document: self.document,
                        positions: &super::StoredPositions::from_slots(|_| {
                            Some(SourcePosition::new(event.span.start))
                        }),
                        context: StoredMemberContext::new(self.context.depth() + 1, false),
                    };
                    let projected = project(&element, &mut emission, &event).map_err(|error| {
                        error.map_domain(|source| {
                            SequenceModelError::Elements(CollectionSourceError::Element {
                                index: ordinal,
                                source: ModelProjectionError::Domain { source },
                            })
                        })
                    })?;
                    ordinal += 1;
                    projected.ok_or(ModelSourceError::Visitor {
                        source: EmissionError::ReplayChanged,
                    })
                })();
                match step {
                    Ok(Projection::Completed) => Ok::<_, Infallible>(ControlFlow::Continue(())),
                    Ok(Projection::Stopped) => Ok(ControlFlow::Break(())),
                    Err(source) => {
                        failure = Some(source);
                        Ok(ControlFlow::Break(()))
                    }
                }
            },
        );
        if let Some(source) = failure {
            return Err(source);
        }
        match walked {
            Ok(_) => {}
            Err(SourceError::Stopped { .. }) => return Ok(Some(Projection::Stopped)),
            Err(source) => return Err(ModelSourceError::Source { source }),
        }
        if self.sequence_stopped::<Element>(offset)? {
            return Ok(Some(Projection::Stopped));
        }
        if let Some((_, sink)) = emission {
            sink.accept(b"]")
                .map_err(|source| ModelSourceError::Visitor { source })?;
            if self.sequence_stopped::<Element>(offset)? {
                return Ok(Some(Projection::Stopped));
            }
        }
        Ok(Some(Projection::Completed))
    }

    fn sequence_workspace<Element: SourceModel>(
        callback_bytes: usize,
    ) -> Result<u64, ProjectionError> {
        type Cause<D> = SequenceModelError<D>;
        checked_workspace_size(
            0,
            &[
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<Emission<'_>>(),
                size_of::<SourceEvent<'_>>(),
                size_of::<&SourceEvent<'_>>(),
                size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, 1>>(),
                size_of::<super::StoredPositions<1>>(),
                size_of::<&CanonicalStoredMembers<'_, '_, '_, '_, A, 1>>(),
                callback_bytes,
                size_of::<usize>(),
                size_of::<Option<ModelSourceError<A::Error, Cause<Element::Error>, EmissionError>>>(
                ),
                size_of::<
                    Result<Projection, ModelSourceError<A::Error, Element::Error, EmissionError>>,
                >(),
                size_of::<Result<std::ops::Range<usize>, SourceError<A::Error, Infallible>>>(),
                size_of::<(
                    &Self,
                    &mut Emission<'_>,
                    &mut usize,
                    &mut Option<ModelSourceError<A::Error, Cause<Element::Error>, EmissionError>>,
                )>(),
            ],
        )
    }

    fn sequence_stopped<Element: SourceModel>(
        &self,
        offset: usize,
    ) -> SequenceCheckpoint<A::Error, Element::Error> {
        checkpoint(self.document, offset)
            .map(|flow| flow.is_break())
            .map_err(|source| ModelSourceError::Source { source })
    }

    pub(super) fn project_frame<D: Error + 'static>(
        &self,
        offset: usize,
        bytes: u64,
    ) -> ModelFlow<MemoryReservation<'workspace, 'resources, A>, A::Error, D, EmissionError> {
        if checkpoint(self.document, offset)
            .map_err(|source| ModelSourceError::Source { source })?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let frame = self.memory().reserve(bytes);
        if projection_checkpoint().map_err(source_error)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame = frame.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission { offset, source },
        })?;
        Ok(checkpoint(self.document, offset)
            .map_err(|source| ModelSourceError::Source { source })?
            .map_continue(|()| frame))
    }
}

pub(super) fn validate_observed_terminal_members<'workspace, 'resources, A, Root, const M: usize>(
    document: &SourceDocument<'_, 'workspace, 'resources, A>,
    (span, first_literal_end, retired): ((u16, u16), Option<NonZeroU16>, u64),
    reply_bytes: usize,
    frame: &mut MemoryReservation<'workspace, 'resources, A>,
) -> Projected<A::Error, Root::Error>
where
    A: ResourceAdmission + ?Sized,
    Root: StoredObjectModel<M>,
{
    if Root::OBSERVED_TERMINAL_PROVES_LAYOUT
        && Root::OBSERVED_SECOND_IDENTITY_BOUNDS
        && document
            .memory
            .admission()
            .live_memory_admission_is_passive()
        && u8::try_from(M).is_ok()
        && M.checked_sub(2) == Some(Root::OBSERVED_LITERALS.len())
        && document.checkpoint.is_none()
        && document
            .memory
            .admission()
            .local_source_checkpoint_is_inert()
        && let Some(first_end) = first_literal_end
        && first_end.get() > span.0
        && first_end.get() < span.1
    {
        let admitted = checked_workspace_size(retired, &[reply_bytes]).map_err(source_error)?;
        let original_entry =
            observed_terminal_literal_workspace::<Root, M>().map_err(source_error)? <= admitted;
        if original_entry
            && checkpoint(document, usize::from(span.0))
                .map_err(|source| ModelSourceError::Source { source })?
                .is_break()
        {
            return Ok(Some(Projection::Stopped));
        }
        let tail = document
            .bytes
            .get(usize::from(first_end.get())..usize::from(span.1));
        if tail
            .and_then(|tail| {
                prove_observed_terminal_literals::<Root, M>(
                    tail,
                    usize::try_from(admitted).unwrap_or(usize::MAX),
                )
            })
            .is_some()
        {
            let verdict = finish_proved_terminal_at::<A, Root::Error>(
                document.memory,
                usize::from(span.0),
                frame,
                retired,
                !original_entry,
            )?;
            if verdict.is_some() {
                return Ok(verdict);
            }
        }
    }
    // A stored root begins at depth one. Its terminal object is one level deeper.
    validate_selected_members_in::<A, Root, CompactStoredPositions<M>, M>(
        (document, || 2),
        (
            usize::from(span.0),
            Some(span.1),
            first_literal_end.is_some(),
            retired,
        ),
        reply_bytes,
        frame,
    )
}

pub(super) fn finish_proved_terminal_at<'workspace, 'resources, A, Domain>(
    memory: &'workspace precision_resource_bounds::ScopedMemory<'resources, A>,
    offset: usize,
    frame: &mut MemoryReservation<'workspace, 'resources, A>,
    retired: u64,
    check_entry: bool,
) -> Projected<A::Error, Domain>
where
    A: ResourceAdmission + ?Sized,
    Domain: Error + 'static,
{
    if check_entry
        && source_checkpoint_at::<A, Infallible>(memory, || offset)
            .map_err(|source| ModelSourceError::Source { source })?
            .is_break()
    {
        return Ok(Some(Projection::Stopped));
    }
    let ControlFlow::Continue(supported) =
        source_checkpoint_support_at::<A, Infallible>(memory, || offset)
            .map_err(|source| ModelSourceError::Source { source })?
    else {
        return Ok(Some(Projection::Stopped));
    };
    if !supported || !memory.admission().local_source_checkpoint_is_inert() {
        return Ok(None);
    }
    // Selection and validation use the already admitted reply in turn.
    for _ in 0..2 {
        match precision_wire_model::projection_checkpoint_after(frame.grow(0)) {
            Ok(ControlFlow::Continue(Ok(()))) => {}
            Ok(ControlFlow::Break(())) => return Ok(Some(Projection::Stopped)),
            Ok(ControlFlow::Continue(Err(source))) => {
                return Err(ModelSourceError::Source {
                    source: SourceError::Admission { offset, source },
                });
            }
            Err(source) => return Err(source_error(source)),
        }
    }
    let released = frame.shrink(retired);
    debug_assert!(released);
    Ok(Some(
        if projection_checkpoint().map_err(source_error)?.is_break() {
            Projection::Stopped
        } else {
            Projection::Completed
        },
    ))
}

fn observed_terminal_literal_workspace<Root: StoredObjectModel<M>, const M: usize>()
-> Result<u64, ProjectionError> {
    let decoder = Root::OBSERVED_LITERALS
        .iter()
        .map(|literal| literal.scratch)
        .max()
        .unwrap_or(0);
    let literals = checked_workspace_size(
        decoder,
        &[
            size_of::<(&[u8], fn(&[u8]) -> Option<&[u8]>)>(),
            size_of::<u8>(),
        ],
    )?;
    let names = size_of::<(&[u8], &str, Option<&[u8]>, u8)>() as u64;
    let bounds = checked_workspace_size(
        super::resource_map::proof_prefix_workspace()?,
        &[size_of::<&[u8]>()],
    )?;
    // The admitted terminal arguments own the document and frame. The
    // resource proof completes before the numbered literals start.
    checked_workspace_size(bounds.max(literals).max(names), &[size_of::<(u16, u16)>()])
}

fn prove_observed_terminal_literals<Root: StoredObjectModel<M>, const M: usize>(
    mut tail: &[u8],
    available: usize,
) -> Option<()> {
    let retained = size_of::<(u16, u16, bool)>() + size_of::<usize>();
    let available = available.checked_sub(retained)?;
    let naming = size_of::<(&[u8], &str, Option<&[u8]>, u8)>();
    let decoding = size_of::<(
        &[u8],
        &super::StoredMemberLiteral,
        fn(&[u8]) -> Option<&[u8]>,
        u8,
    )>();
    if naming > available {
        return None;
    }
    let bounds = declared_member_value(tail, Root::MEMBERS.get(1)?, false)?;
    let width =
        super::resource_map::prove_prefix(bounds, available.checked_sub(size_of::<&[u8]>())?)?;
    tail = bounds.get(usize::from(width.get())..)?;
    let literal_scratch = available.checked_sub(decoding)?;
    let mut index = 2_u8;
    while usize::from(index) < M {
        tail = declared_member_value(tail, Root::MEMBERS.get(usize::from(index))?, false)?;
        tail = Root::OBSERVED_LITERALS
            .get(usize::from(index - 2))?
            .read_tail_in(tail, literal_scratch)?;
        index += 1;
    }
    (tail == b"}").then_some(())
}

fn validate_selected_members_in<'workspace, 'resources, A, Root, Positions, const M: usize>(
    source: (
        &SourceDocument<'_, 'workspace, 'resources, A>,
        impl FnOnce() -> usize,
    ),
    (offset, observed_end, first_literal, retired): (usize, Option<u16>, bool, u64),
    reply_bytes: usize,
    frame: &mut MemoryReservation<'workspace, 'resources, A>,
) -> Projected<A::Error, Root::Error>
where
    A: ResourceAdmission + ?Sized,
    Root: StoredObjectModel<M>,
    Positions: FieldwisePositions<M>,
{
    let (preparation, temporary) =
        selected_member_preparation::<A>(reply_bytes).map_err(source_error)?;
    let positions_in_reply = if observed_end.is_some()
        && u16::try_from(offset).is_ok()
        && source.0.checkpoint.is_none()
        && source
            .0
            .memory
            .admission()
            .local_source_checkpoint_is_inert()
    {
        // The table can coexist with a scanner or a raw admission reply.
        // It retires before a selected refusal becomes a typed model result.
        let working = inert_observed_position_scan_bytes::<Positions, M>()
            .max(size_of::<Result<ControlFlow<(), bool>, ProjectionError>>())
            .max(size_of::<Result<(), A::Error>>());
        let spare = reply_bytes
            .max(preparation)
            .saturating_sub(working)
            .min(size_of::<Positions>());
        u8::try_from(spare).unwrap_or(u8::MAX)
    } else {
        0
    };
    // The source support check completes before the position table exists.
    // Only the pure scanner can share its empty reply with those positions.
    let positions = size_of::<Positions>() - usize::from(positions_in_reply);
    let loan_state = if positions_in_reply == 0 {
        0
    } else {
        size_of::<Option<SelectedSourceSupport>>()
    };
    let bytes = checked_workspace_size(temporary, &[positions, loan_state, size_of::<u64>()])
        .map_err(source_error)?;
    if checkpoint(source.0, offset)
        .map_err(|source| ModelSourceError::Source { source })?
        .is_break()
    {
        return Ok(Some(Projection::Stopped));
    }
    let retained_before = frame.retained_bytes().checked_sub(retired).ok_or_else(|| {
        source_error(precision_wire_model::ProjectionError::UnreportedTypedFailure)
    })?;
    let borrowed = BorrowedMemberFrame {
        frame,
        retained_before,
    };
    // The terminal caller moves its retired view into this new phase.
    let admitted = if bytes >= retired {
        borrowed.frame.grow(bytes - retired)
    } else {
        let released = borrowed.frame.shrink(retired - bytes);
        debug_assert!(released);
        let difference = usize::from(positions_in_reply).saturating_sub(loan_state) as u64;
        if positions_in_reply != 0 && retired - bytes <= difference {
            // Preserve the live-account check during the terminal handoff.
            borrowed.frame.grow(0)
        } else {
            Ok(())
        }
    };
    if projection_checkpoint().map_err(source_error)?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    admitted.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission { offset, source },
    })?;
    if checkpoint(source.0, offset)
        .map_err(|source| ModelSourceError::Source { source })?
        .is_break()
    {
        return Ok(Some(Projection::Stopped));
    }
    project_selected_members_in::<A, Root, Positions, M>(
        source,
        (offset, observed_end, first_literal),
        reply_bytes,
        None,
        positions_in_reply,
        &mut *borrowed.frame,
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "one admission and the releases of its guards stay in one body, where their order reads"
)]
fn project_selected_members_in<'workspace, 'resources, A, Root, Positions, const M: usize>(
    (document, depth): (
        &SourceDocument<'_, 'workspace, 'resources, A>,
        impl FnOnce() -> usize,
    ),
    (offset, observed_end, first_literal): (usize, Option<u16>, bool),
    reply_bytes: usize,
    emission: Option<&mut Emission<'_>>,
    positions_in_reply: u8,
    frame: &mut MemoryReservation<'workspace, 'resources, A>,
) -> Projected<A::Error, Root::Error>
where
    A: ResourceAdmission + ?Sized,
    Root: StoredObjectModel<M>,
    Positions: FieldwisePositions<M>,
{
    let original_support = if positions_in_reply != 0 {
        let support = source_checkpoint_support_at::<A, Infallible>(document.memory, || offset)
            .map_err(|source| ModelSourceError::Source { source })?;
        let ControlFlow::Continue(supported) = support else {
            return Ok(Some(Projection::Stopped));
        };
        let inert = supported
            && document
                .memory
                .admission()
                .local_source_checkpoint_is_inert();
        if !inert {
            // This original account needs the general scanner. Admit its
            // position table before placing it beside that scanner's reply.
            let admitted = frame.grow(u64::from(positions_in_reply));
            match projection_checkpoint() {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => return Ok(Some(Projection::Stopped)),
                Err(cause) => {
                    drop(admitted);
                    return Err(source_error(cause));
                }
            }
            admitted.map_err(|source| ModelSourceError::Source {
                source: SourceError::Admission { offset, source },
            })?;
        }
        Some(if inert {
            SelectedSourceSupport::Inert(positions_in_reply)
        } else if supported {
            SelectedSourceSupport::Active
        } else {
            SelectedSourceSupport::Unavailable
        })
    } else {
        None
    };
    let (preparation, _) = selected_member_preparation::<A>(reply_bytes).map_err(source_error)?;
    let mut positions = Positions::empty();
    let (layout, loan) = if let Some(SelectedSourceSupport::Inert(loan)) = original_support {
        let selected = (|| -> Result<ControlFlow<(), bool>, ProjectionError> {
            if projection_checkpoint()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let start =
                u16::try_from(offset).map_err(|_| ProjectionError::UnreportedTypedFailure)?;
            let end = observed_end.ok_or(ProjectionError::UnreportedTypedFailure)?;
            let found = select_inert_observed_positions::<Positions, M>(
                document.bytes,
                start,
                end,
                &mut positions,
            );
            Ok(projection_checkpoint()?.map_continue(|()| found))
        })();
        match selected {
            Ok(ControlFlow::Continue(true)) => (SelectedObjectLayout::Observed, loan),
            outcome => {
                drop(positions);
                return match outcome {
                    Ok(ControlFlow::Break(())) => Ok(Some(Projection::Stopped)),
                    Err(cause) => Err(source_error(cause)),
                    _ => Err(ModelSourceError::Source {
                        source: SourceError::UnreportedTypedFailure,
                    }),
                };
            }
        }
    } else {
        let ControlFlow::Continue(layout) = scan_selected_object_positions(
            document,
            offset,
            &Root::MEMBERS,
            (observed_end, original_support),
            &mut positions,
            frame,
            preparation,
        )
        .map_err(|source| ModelSourceError::Source { source })?
        else {
            return Ok(Some(Projection::Stopped));
        };
        (layout, 0)
    };
    if layout == SelectedObjectLayout::Unsupported {
        return Ok(None);
    }
    let child_reply = projected_member_reply_bytes::<A, Root::Error>();
    // Only validation in the shared frame can use the still-empty enclosing reply.
    let available = if emission.is_none() { reply_bytes } else { 0 };
    let projected_workspace = checked_workspace_size(
        0,
        &[
            size_of::<CanonicalStoredMembers<'_, '_, '_, '_, A, M>>(),
            child_reply.saturating_sub(available),
            usize::from(loan),
        ],
    );
    let projection_bytes = match projected_workspace {
        Ok(bytes) => bytes,
        Err(cause) => {
            drop(positions);
            return Err(source_error(cause));
        }
    };
    // The selection reply is finished. Its frame keeps the admission
    // reply and the checkpoint live while the next phase is authorized.
    let (_, preparation) = selected_member_preparation::<A>(reply_bytes).map_err(source_error)?;
    if projection_bytes > preparation {
        if let Err(source) = frame.grow(projection_bytes - preparation) {
            // The state table remains in the vacant reply through the raw
            // admission. Retire it before the checkpoint selects a cause.
            drop(positions);
            match projection_checkpoint() {
                Ok(ControlFlow::Continue(())) => {}
                Ok(ControlFlow::Break(())) => return Ok(Some(Projection::Stopped)),
                Err(cause) => {
                    drop(source);
                    return Err(source_error(cause));
                }
            }
            return Err(ModelSourceError::Source {
                source: SourceError::Admission { offset, source },
            });
        }
        if projection_checkpoint().map_err(source_error)?.is_break() {
            return Ok(Some(Projection::Stopped));
        }
    } else {
        let released = frame.shrink(preparation - projection_bytes);
        debug_assert!(released);
        if projection_checkpoint().map_err(source_error)?.is_break() {
            return Ok(Some(Projection::Stopped));
        }
    }
    let observed = if !first_literal || layout != SelectedObjectLayout::Observed {
        ObservedFields::None
    } else if emission.is_none()
        && observed_terminal_workspace::<Root, A, Positions, M>()
            >= checkpoint_reply_bytes::<A, Infallible>()
                + size_of::<(&SourceDocument<'_, '_, '_, A>, SourcePosition)>()
        && has_complete_observed_fields::<Root, A, _, M>(document, &positions)
    {
        ObservedFields::Complete
    } else {
        ObservedFields::First
    };
    let members = CanonicalStoredMembers {
        document,
        positions: &positions,
        context: StoredMemberContext::new(depth(), false),
    };
    let ControlFlow::Continue(accepted) =
        Root::accepts_layout(&members).map_err(|source| ModelSourceError::Source { source })?
    else {
        return Ok(Some(Projection::Stopped));
    };
    if !accepted {
        return Ok(None);
    }
    if matches!(observed, ObservedFields::Complete) {
        // Only the original document and concrete positions are live after
        // the layout verdict. The borrowed member view's remaining storage
        // joins the still-empty projection reply for the proved replay.
        if projection_checkpoint().map_err(source_error)?.is_break() {
            return Ok(Some(Projection::Stopped));
        }
        let ControlFlow::Continue(index) =
            replay_observed_fields::<Root, A, _, M>((document, &positions), true)?
        else {
            return Ok(Some(Projection::Stopped));
        };
        if usize::from(index) != M {
            return Err(source_error(ProjectionError::UnreportedTypedFailure));
        }
        return Ok(Some(
            if projection_checkpoint().map_err(source_error)?.is_break() {
                Projection::Stopped
            } else {
                Projection::Completed
            },
        ));
    }
    let borrowed_validation = emission.is_none();
    let emitting = emission.as_ref().is_some_and(|target| target.is_some());
    let fields = if borrowed_validation {
        StoredMemberValidation::<'_, '_, '_, '_, '_, A, Root::Error, M>::workspace_bytes()
    } else {
        size_of::<usize>()
            + if emitting {
                size_of::<(&str, Emission<'_>)>()
            } else {
                0
            }
    };
    let admitted = frame.grow(fields as u64);
    if projection_checkpoint().map_err(source_error)?.is_break() {
        return Ok(Some(Projection::Stopped));
    }
    admitted.map_err(|source| ModelSourceError::Source {
        source: SourceError::Admission { offset, source },
    })?;
    if borrowed_validation {
        let checkpointing = checkpoint_reply_bytes::<A, Infallible>()
            + size_of::<(&SourceDocument<'_, '_, '_, A>, SourcePosition)>()
            + size_of::<(
                &CanonicalStoredMembers<'_, '_, '_, '_, A, M>,
                &mut MemoryReservation<'_, '_, A>,
            )>();
        let first_literal =
            matches!(observed, ObservedFields::First) && checkpointing <= child_reply + fields;
        return validate_projected_fields::<Root, A, M>(&members, frame, first_literal).map(Some);
    }
    project_fields::<Root, A, M>(&members, emission.and_then(reborrow_emission)).map(Some)
}

pub(super) fn checkpoint_proved_literal<E: From<precision_wire_model::ProjectionError>>(
    mut checkpoint: impl FnMut() -> Result<ControlFlow<()>, E>,
) -> Result<ControlFlow<()>, E> {
    if checkpoint()?.is_break() || projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    checkpoint()
}

fn selected_member_preparation<A: ResourceAdmission + ?Sized>(
    reply_bytes: usize,
) -> Result<(usize, u64), precision_wire_model::ProjectionError> {
    let selected = size_of::<
        Result<ControlFlow<(), SelectedObjectLayout>, SourceError<A::Error, Infallible>>,
    >();
    let admission = selected_member_admission_reply::<A>();
    let preparation = selected
        .max(admission)
        .max(declared_selection_reply_bytes::<A>());
    let bytes = checked_workspace_size(
        preparation.saturating_sub(reply_bytes) as u64,
        &[size_of::<(&mut MemoryReservation<'_, '_, A>, usize)>()],
    )?;
    Ok((preparation, bytes))
}

const fn selected_member_admission_reply<A: ResourceAdmission + ?Sized>() -> usize {
    size_of::<Result<(), A::Error>>()
        + size_of::<Result<ControlFlow<()>, precision_wire_model::ProjectionError>>()
}

fn source_error<A: Error + 'static, D: Error + 'static>(
    source: precision_wire_model::ProjectionError,
) -> ModelSourceError<A, D, EmissionError> {
    ModelSourceError::Source {
        source: source.into(),
    }
}

#[cfg(test)]
mod borrowed_member_frame_tests {
    use super::*;
    use precision_resource_bounds::{ResourceBounds, ScopedMemory};
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn borrowed_member_scope_restores_parent_and_live_sibling_on_unwind() {
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(16).unwrap();
        let mut parent = memory.reserve(24).unwrap();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let retained_before = parent.retained_bytes();
            let lease = BorrowedMemberFrame {
                frame: &mut parent,
                retained_before,
            };
            lease.frame.grow(32).unwrap();
            assert_eq!(memory.retained_bytes(), 72);
            std::panic::resume_unwind(Box::new(()));
        }));
        assert!(result.is_err());
        assert_eq!(parent.retained_bytes(), 24);
        assert_eq!(memory.retained_bytes(), 40);
        drop(parent);
        assert_eq!(memory.retained_bytes(), 16);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}
