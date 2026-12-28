use std::{collections::BTreeSet, convert::Infallible, ops::ControlFlow};

use justjson::parser::Token;
use precision_binary_model::SHA256_HEX_CHARS;
use precision_claims::{
    FactKind, FactKindSetSource, OutputScope, OutputScopeSourceError,
    OutputScopeSourceErrorAddressPayloadError, OutputScopeSourceErrorTypesPayloadError,
};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission};
use precision_types::TypeId;
use precision_wire_model::{
    BufferedModelError, CanonicalSequence, CollectionSourceError, ModelProjectionError,
    ObjectModelError, Projection, SequenceModelError, SourceModel, checked_workspace_size,
    projection_checkpoint,
};

use super::member_literal::{image_stage_tail, is_sha256_literal};
use super::nested::{Emission, Projected, emit_value, reborrow_emission};
use super::value::{
    checkpoint, checkpoint_reply_bytes, source_checkpoint_at, source_checkpoint_support_at,
};
use super::{CanonicalStoredMembers, ModelSourceError, SourceDocument, StoredObjectModel};
use crate::codec::{SourceError, SourceEvent, SourceMode, visit_source};

type KindSetError = <FactKindSetSource as SourceModel>::Error;
type ScopesError = SequenceModelError<OutputScopeSourceError>;
const KIND_COUNT: usize = FactKind::ALL.len();
const SCOPE_EMISSION_CHUNK_BYTES: usize = 4096;
const _: () = assert!(KIND_COUNT <= u8::MAX as usize);

// Lexical proof and checked projection use the same ordered decoder.
// In validation the checker is zero-sized; the replay runs after this state is retired.
struct ScopeReader<'source, Check> {
    tail: &'source [u8],
    check: Check,
}

type DigestToken = [u8; SHA256_HEX_CHARS + 2];

impl<'source, Check: FnMut(&[u8]) -> ControlFlow<()>> ScopeReader<'source, Check> {
    fn take(&mut self, token: &[u8]) -> bool {
        let Some(tail) = self.tail.strip_prefix(token) else {
            return false;
        };
        self.tail = tail;
        true
    }

    fn require(&mut self, token: &[u8]) -> Option<()> {
        self.take(token).then_some(())
    }

    fn member(&mut self, name: &str) -> Option<()> {
        self.require(b"\"")?;
        self.require(name.as_bytes())?;
        self.require(b"\":")
    }

    fn start_array(&mut self) -> Option<bool> {
        self.require(b"[")?;
        Some(!self.take(b"]"))
    }

    fn next_item(&mut self) -> Option<bool> {
        if self.take(b"]") {
            return Some(false);
        }
        self.require(b",")?;
        Some(true)
    }

    fn checkpoint(&mut self) -> Option<()> {
        (self.check)(self.tail).is_continue().then_some(())
    }

    fn digest(&mut self) -> Option<&'source DigestToken> {
        let value = self.tail.first_chunk()?;
        if !is_sha256_literal(value) {
            return None;
        }
        self.tail = self.tail.get(value.len()..)?;
        Some(value)
    }

    fn kind(&mut self) -> Option<FactKind> {
        self.require(b"\"")?;
        let mut index = 0_u8;
        while let Some(kind) = FactKind::ALL.get(usize::from(index)).copied() {
            if self.tail.starts_with(kind.name().as_bytes()) {
                let width = u8::try_from(kind.name().len()).ok()?;
                if self.tail.get(usize::from(width)) == Some(&b'"') {
                    self.tail = self.tail.get(usize::from(width) + 1..)?;
                    return Some(kind);
                }
            }
            index += 1;
        }
        None
    }

    fn set<T: Ord>(mut self, read: impl Fn(&mut Self) -> Option<T>) -> Option<Self> {
        self.require(b"[")?;
        if self.take(b"]") {
            return Some(self);
        }
        let mut previous = None;
        loop {
            self.checkpoint()?;
            let item = read(&mut self)?;
            if previous.is_some_and(|previous| previous >= item) {
                return None;
            }
            previous = Some(item);
            if !self.next_item()? {
                break;
            }
        }
        Some(self)
    }

    fn scope(mut self) -> Option<Self> {
        const ADDRESS: [&str; 4] = <OutputScope as StoredObjectModel<4>>::MEMBERS;
        const TYPES: [&str; 3] = <OutputScope as StoredObjectModel<3>>::MEMBERS;
        let address = self.tail.starts_with(br#"{"input":"#);
        self.require(b"{")?;
        if address {
            self.member(ADDRESS[0])?;
            self.digest()?;
            self.require(b",")?;
            self.member(ADDRESS[1])?;
            self = self.set(Self::kind)?;
            self.require(b",")?;
            self.member(ADDRESS[2])?;
            self.require(br#""address""#)?;
            self.require(b",")?;
            self.member(ADDRESS[3])?;
            self.tail = image_stage_tail(self.tail)?;
        } else {
            self.member(TYPES[0])?;
            self = self.set(Self::kind)?;
            self.require(b",")?;
            self.member(TYPES[1])?;
            self.require(br#""types""#)?;
            self.require(b",")?;
            self.member(TYPES[2])?;
            self = self.set(Self::digest)?;
        }
        self.require(b"}")?;
        Some(self)
    }
}

fn canonical_scopes(source: &[u8], check: impl FnMut(&[u8]) -> ControlFlow<()>) -> Option<&[u8]> {
    let mut read = ScopeReader {
        tail: source,
        check,
    };
    if read.start_array()? {
        loop {
            read.checkpoint()?;
            read = read.scope()?;
            if !read.next_item()? {
                break;
            }
        }
    }
    Some(read.tail)
}

pub(super) const OBSERVED_SCOPE_SCRATCH: u64 = {
    // The cursor stays live with the current scope and one member decoder.
    // Match a kind's spelling before keeping its length or suffix.
    const KEYS: usize = size_of::<(&mut (), &mut (), &str)>() + size_of::<Option<&[u8]>>();
    const KINDS: usize = size_of::<(&mut (), &mut (), Option<FactKind>)>()
        + size_of::<(u8, FactKind, u8, Option<&[u8]>)>();
    const TYPES: usize = size_of::<(&mut (), &mut (), Option<&DigestToken>)>()
        + size_of::<(&DigestToken, Option<&[u8]>)>();
    const SET: usize = if KINDS > TYPES { KINDS } else { TYPES };
    (size_of::<ScopeReader<'_, ()>>() + if KEYS > SET { KEYS } else { SET }) as u64
};

pub(super) fn observed_scope_tail(source: &[u8]) -> Option<&[u8]> {
    canonical_scopes(source, |_| ControlFlow::Continue(()))
}

pub(super) fn observed_scope_workspace<A: ResourceAdmission + ?Sized>() -> usize {
    checkpoint_reply_bytes::<A, Infallible>().max(size_of::<Option<&u8>>())
        + size_of::<(&SourceDocument<'_, '_, '_, A>, (u16, u16, u8, bool, u8))>()
}

#[expect(
    clippy::indexing_slicing,
    reason = "the proved bounds of the scope lie within the document"
)]
pub(super) fn replay_observed_scope<A: ResourceAdmission + ?Sized>(
    document: &SourceDocument<'_, '_, '_, A>,
    start: u16,
    end: u16,
) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible>> {
    match source_checkpoint_support_at::<A, Infallible>(document.memory, move || {
        usize::from(start)
    })? {
        ControlFlow::Break(()) => return Ok(ControlFlow::Break(())),
        ControlFlow::Continue(false) => {
            return Err(precision_wire_model::ProjectionError::MissingScratchCheckpoint.into());
        }
        ControlFlow::Continue(true) => {}
    }
    if source_checkpoint_at::<A, Infallible>(document.memory, move || usize::from(start))?
        .is_break()
        || projection_checkpoint()?.is_break()
        || source_checkpoint_at::<A, Infallible>(document.memory, move || usize::from(start))?
            .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }

    // These proved string tokens contain no escapes. Nesting distinguishes
    // commas in the scope's object from separators between array elements.
    let mut depth = 0_u8;
    let mut quoted = false;
    let mut next = start;
    while next < end {
        let byte = document.bytes[usize::from(next)];
        next += 1;
        let visit = match byte {
            b'"' => {
                quoted = !quoted;
                false
            }
            _ if quoted => false,
            b'[' => {
                depth += 1;
                document.bytes[usize::from(next)] != b']'
            }
            b'{' => {
                depth += 1;
                false
            }
            b']' | b'}' => {
                depth -= 1;
                false
            }
            b',' => matches!(depth, 1 | 3),
            _ => false,
        };
        if visit
            && source_checkpoint_at::<A, Infallible>(document.memory, move || usize::from(next))?
                .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
    }
    source_checkpoint_at::<A, Infallible>(document.memory, move || usize::from(end))
}

macro_rules! scope_field {
    ($result:expr, $variant:ident, $payload:ident, $ordinal:literal, $field:ident) => {
        $result.map_err(|error| {
            error.map_domain(|source| {
                let field = $payload::$field {
                    source: Box::new(ModelProjectionError::Domain { source }),
                };
                let payload = ObjectModelError::Members(CollectionSourceError::Element {
                    index: $ordinal,
                    source: field,
                });
                OutputScopeSourceError::$variant {
                    source: Box::new(ModelProjectionError::Domain {
                        source: BufferedModelError::Domain { source: payload },
                    }),
                }
            })
        })
    };
}

impl StoredObjectModel<4> for OutputScope {
    const MEMBERS: [&'static str; 4] = ["input", "kinds", "scope", "stage"];

    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 4>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        if members.has_text(2, "address") && members.is_text(0) && members.is_text(3) {
            members.is_text_array(1)
        } else {
            Ok(ControlFlow::Continue(false))
        }
    }

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 4>,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, Self::Error> {
        match index {
            0 => scope_field!(
                members.project_input_identity(index, emission),
                PayloadAddress,
                OutputScopeSourceErrorAddressPayloadError,
                0,
                Field0
            ),
            1 => scope_field!(
                members.project_scope_kinds(index, emission),
                PayloadAddress,
                OutputScopeSourceErrorAddressPayloadError,
                1,
                Field2
            ),
            2 => scope_tag("address", emission),
            3 => scope_field!(
                members.project_image_stage(index, emission),
                PayloadAddress,
                OutputScopeSourceErrorAddressPayloadError,
                2,
                Field1
            ),
            _ => Ok(None),
        }
    }
}

impl StoredObjectModel<3> for OutputScope {
    const MEMBERS: [&'static str; 3] = ["kinds", "scope", "types"];

    fn accepts_layout<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3>,
    ) -> Result<ControlFlow<(), bool>, SourceError<A::Error, Infallible>> {
        if !members.has_text(1, "types") {
            return Ok(ControlFlow::Continue(false));
        }
        match members.is_text_array(0)? {
            ControlFlow::Continue(true) => members.is_text_array(2),
            outcome => Ok(outcome),
        }
    }

    fn project_member<A: ResourceAdmission + ?Sized>(
        members: &CanonicalStoredMembers<'_, '_, '_, '_, A, 3>,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, Self::Error> {
        match index {
            0 => scope_field!(
                members.project_scope_kinds(index, emission),
                PayloadTypes,
                OutputScopeSourceErrorTypesPayloadError,
                0,
                Field1
            ),
            1 => scope_tag("types", emission),
            2 => scope_field!(
                members.project_field::<BTreeSet<TypeId>>(index, emission),
                PayloadTypes,
                OutputScopeSourceErrorTypesPayloadError,
                1,
                Field0
            ),
            _ => Ok(None),
        }
    }
}

fn scope_tag<A: std::error::Error + 'static>(
    tag: &str,
    mut emission: Emission<'_>,
) -> Projected<A, OutputScopeSourceError> {
    let outcome =
        emit_value(&mut emission, &tag).map_err(|source| ModelSourceError::Visitor { source })?;
    Ok(Some(match outcome {
        ControlFlow::Continue(()) => Projection::Completed,
        ControlFlow::Break(()) => Projection::Stopped,
    }))
}

impl<A: ResourceAdmission + ?Sized, const N: usize> CanonicalStoredMembers<'_, '_, '_, '_, A, N> {
    fn project_scope_kinds(
        &self,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, KindSetError> {
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let offset = position.value();
        let stopped = |offset| {
            checkpoint(self.document, offset)
                .map(|flow| flow.is_break())
                .map_err(|source| ModelSourceError::Source { source })
        };
        if stopped(offset)? {
            return Ok(Some(Projection::Stopped));
        }
        if self.document.bytes.get(offset) != Some(&b'[') {
            return self.project_field::<FactKindSetSource>(index, emission);
        }
        let bytes = Self::scope_kinds_workspace().map_err(|source| ModelSourceError::Source {
            source: source.into(),
        })?;
        let frame = self.memory().reserve(bytes);
        if precision_wire_model::projection_checkpoint()
            .map_err(|source| ModelSourceError::Source {
                source: source.into(),
            })?
            .is_break()
        {
            return Ok(Some(Projection::Stopped));
        }
        let frame = frame.map_err(|source| ModelSourceError::Source {
            source: SourceError::Admission { offset, source },
        })?;
        let mut kinds = [None; KIND_COUNT];
        let mut order = CanonicalSequence::new();
        let mut index_in_set = 0;
        let mut fallback = false;
        let mut failure = None;
        let scanned = visit_source(
            self.document.bytes,
            self.memory(),
            SourceMode::Subvalue { offset },
            &mut |event| {
                match checkpoint(self.document, event.span.start) {
                    Ok(ControlFlow::Continue(())) => {}
                    Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
                    Err(cause) => {
                        failure = Some(cause);
                        return Ok(ControlFlow::Break(()));
                    }
                }
                if event.depth != 1 || matches!(event.token, Token::Comma | Token::ArrayEnd) {
                    return Ok(ControlFlow::Continue(()));
                }
                let kind = match event.token {
                    Token::String(text) => FactKind::ALL
                        .iter()
                        .copied()
                        .find(|kind| text.decoded().eq(kind.name().chars())),
                    _ => None,
                };
                let Some(kind) = kind else {
                    // The full model retains priority for any element-domain refusal, even after an
                    // ordering violation in the known prefix.
                    fallback = true;
                    return Ok(ControlFlow::Break(()));
                };
                if let Some(slot) = kinds.get_mut(index_in_set) {
                    *slot = Some(kind);
                }
                index_in_set += 1;
                order.admit(kind);
                Ok::<_, Infallible>(ControlFlow::Continue(()))
            },
        );
        if let Some(source) = failure {
            return Err(ModelSourceError::Source { source });
        }
        match scanned {
            Ok(_) | Err(SourceError::Stopped { .. }) if fallback => {
                drop(frame);
                return self.project_field::<FactKindSetSource>(index, emission);
            }
            Ok(_) => {}
            Err(SourceError::Stopped { .. }) => return Ok(Some(Projection::Stopped)),
            Err(source) => return Err(ModelSourceError::Source { source }),
        }
        if stopped(offset)? {
            return Ok(Some(Projection::Stopped));
        }
        order.check().map_err(|source| ModelSourceError::Domain {
            source: source.into(),
        })?;
        Self::emit_scope_kinds(kinds, emission, offset, stopped)
    }

    fn scope_kinds_workspace() -> Result<u64, precision_wire_model::ProjectionError> {
        checked_workspace_size(
            0,
            &[
                size_of::<[Option<FactKind>; KIND_COUNT]>(),
                size_of::<CanonicalSequence<FactKind>>(),
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<Option<SourceError<A::Error, Infallible>>>(),
                size_of::<SourceEvent<'_>>(),
                size_of::<(usize, bool, Option<FactKind>, Emission<'_>)>(),
                size_of::<(
                    &Self,
                    &mut [Option<FactKind>; KIND_COUNT],
                    &mut CanonicalSequence<FactKind>,
                    &mut usize,
                    &mut bool,
                    &mut Option<SourceError<A::Error, Infallible>>,
                )>(),
                size_of::<Result<std::ops::Range<usize>, SourceError<A::Error, Infallible>>>(),
                size_of::<Projected<A::Error, KindSetError>>(),
            ],
        )
    }

    fn emit_scope_kinds(
        kinds: [Option<FactKind>; KIND_COUNT],
        mut emission: Emission<'_>,
        offset: usize,
        stopped: impl Fn(
            usize,
        ) -> Result<
            bool,
            ModelSourceError<A::Error, KindSetError, crate::codec::EmissionError>,
        >,
    ) -> Projected<A::Error, KindSetError> {
        if let Some((mode, sink)) = emission.as_mut() {
            sink.accept(b"[")
                .map_err(|source| ModelSourceError::Visitor { source })?;
            for (index, kind) in kinds
                .into_iter()
                .map_while(std::convert::identity)
                .enumerate()
            {
                if stopped(offset)? {
                    return Ok(Some(Projection::Stopped));
                }
                if index != 0 {
                    sink.accept(b",")
                        .map_err(|source| ModelSourceError::Visitor { source })?;
                    if stopped(offset)? {
                        return Ok(Some(Projection::Stopped));
                    }
                }
                crate::codec::emit_scoped(&kind, *mode, *sink)
                    .map_err(|source| ModelSourceError::Visitor { source })?;
            }
            if stopped(offset)? {
                return Ok(Some(Projection::Stopped));
            }
            sink.accept(b"]")
                .map_err(|source| ModelSourceError::Visitor { source })?;
        }
        Ok(Some(if stopped(offset)? {
            Projection::Stopped
        } else {
            Projection::Completed
        }))
    }

    /// Projects the ordered scope array with independent members for either exact object variant.
    ///
    /// Each element with another layout or representation uses the existing staged scope model.
    ///
    /// # Errors
    /// Original source, indexed scope model or emission refusal.
    pub fn project_output_scopes(
        &self,
        index: usize,
        mut emission: Emission<'_>,
    ) -> Projected<A::Error, ScopesError> {
        if let Some(projected) =
            self.project_canonical_output_scopes(index, reborrow_emission(&mut emission))?
        {
            return Ok(Some(projected));
        }
        self.project_sequence_with::<OutputScope>(index, emission, |element, output, _| {
            element
                .project_object_with_alternative::<OutputScope, 4, 3>(0, reborrow_emission(output))
        })
    }

    fn project_canonical_output_scopes(
        &self,
        index: usize,
        emission: Emission<'_>,
    ) -> Projected<A::Error, ScopesError> {
        let Some(position) = self.positions.get(index) else {
            return Ok(None);
        };
        let offset = position.value();
        let source = self.document.tail_at(offset);
        if self.document.checkpoint.is_some() {
            return Ok(None);
        }
        if source.starts_with(b"[]") {
            return self.project_local_literal(index, emission, 0, |bytes| bytes.get(..2));
        }
        if !(source.starts_with(br#"[{"input":"#) || source.starts_with(br#"[{"kinds":"#)) {
            return Ok(None);
        }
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
        checked.map_err(|source| source_error(SourceError::Admission { offset, source }))?;
        let bytes = checked_workspace_size(
            OBSERVED_SCOPE_SCRATCH,
            &[
                size_of::<MemoryReservation<'_, '_, A>>(),
                size_of::<Option<SourceError<A::Error, Infallible>>>(),
                size_of::<Result<ControlFlow<()>, SourceError<A::Error, Infallible>>>(),
                size_of::<Projected<A::Error, ScopesError>>(),
                size_of::<(&Self, usize, Emission<'_>)>(),
                size_of::<(
                    &Self,
                    &mut bool,
                    &mut Option<SourceError<A::Error, Infallible>>,
                )>(),
                size_of::<(&[u8], core::slice::Chunks<'_, u8>, Option<&[u8]>, usize)>(),
            ],
        )
        .map_err(SourceError::from)
        .map_err(source_error)?;
        let ControlFlow::Continue(_frame) = self.project_frame(offset, bytes)? else {
            return Ok(Some(Projection::Stopped));
        };
        let mut stopped = false;
        let mut failure = None;
        let tail = canonical_scopes(source, |remaining: &[u8]| {
            let position = self.document.bytes.len() - remaining.len();
            match checkpoint(self.document, position) {
                Ok(ControlFlow::Continue(())) => return ControlFlow::Continue(()),
                Ok(ControlFlow::Break(())) => stopped = true,
                Err(source) => failure = Some(source),
            }
            ControlFlow::Break(())
        });
        if let Some(source) = failure {
            return Err(source_error(source));
        }
        if stopped {
            return Ok(Some(Projection::Stopped));
        }
        let Some(tail) = tail else {
            return Ok(None);
        };
        let value = super::before_tail(source, tail);
        if let Some((_, sink)) = emission {
            let mut position = offset;
            for chunk in value.chunks(SCOPE_EMISSION_CHUNK_BYTES) {
                if checkpoint(self.document, position)
                    .map_err(source_error)?
                    .is_break()
                {
                    return Ok(Some(Projection::Stopped));
                }
                sink.accept(chunk)
                    .map_err(|source| ModelSourceError::Visitor { source })?;
                position += chunk.len();
            }
        }
        Ok(Some(
            checkpoint(self.document, offset + value.len())
                .map_err(source_error)?
                .into(),
        ))
    }
}

#[cfg(test)]
mod canonical_scope_tests {
    use super::*;

    #[test]
    fn mixed_scopes_select_each_array_element_and_require_sorted_sets() {
        let input = "00".repeat(32);
        let first_type = "42".repeat(32);
        let second_type = "ab".repeat(32);
        let address = format!(
            r#"{{"input":"{input}","kinds":["call_targets","cross_references"],"scope":"address","stage":"file_image"}}"#
        );
        let types =
            format!(r#"{{"kinds":[],"scope":"types","types":["{first_type}","{second_type}"]}}"#);
        let row = format!("[{address},{types}],");
        let mut checkpoints = Vec::new();
        assert_eq!(
            canonical_scopes(row.as_bytes(), |remaining| {
                checkpoints.push(row.len() - remaining.len());
                ControlFlow::Continue(())
            }),
            Some(b",".as_slice())
        );
        let expected = [
            row.find(&address).unwrap(),
            row.find(r#""call_targets""#).unwrap(),
            row.find(r#""cross_references""#).unwrap(),
            row.find(&types).unwrap(),
            row.find(&format!("\"{first_type}\"")).unwrap(),
            row.find(&format!("\"{second_type}\"")).unwrap(),
        ];
        assert_eq!(checkpoints, expected);
        let out_of_order = row.replace(
            "call_targets\",\"cross_references",
            "cross_references\",\"call_targets",
        );
        assert!(observed_scope_tail(out_of_order.as_bytes()).is_none());
        let duplicate = row.replace(&second_type, &first_type);
        assert!(observed_scope_tail(duplicate.as_bytes()).is_none());
    }
}
