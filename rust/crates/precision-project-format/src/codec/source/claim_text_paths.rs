use precision_attribution::{AuthorKind, ClientKind, ModelKind};
use precision_bounded_text::TextKind;
use precision_claims::{EvidenceDetailKind, ProducerNameKind, ProducerVersionKind, SymbolNameKind};
use precision_wire_model::SourcePosition;

use crate::codec::stored_root::StoredPositions;

/// Positions of the identity text leaves in one checked immutable Claim content object.
#[derive(Debug)]
pub(in crate::codec) struct ClaimTextPaths<'source> {
    document: &'source [u8],
    content: SourcePosition,
    positions: StoredPositions<8>,
}

impl<'source> ClaimTextPaths<'source> {
    pub(in crate::codec) fn from_checked_fields(
        document: &'source [u8],
        content: SourcePosition,
        producer: Option<[SourcePosition; 3]>,
        attribution: [Option<SourcePosition>; 3],
        name: Option<SourcePosition>,
        detail: Option<SourcePosition>,
    ) -> Self {
        Self {
            document,
            content,
            positions: StoredPositions::from_slots(|slot| match slot {
                0..=2 => producer.and_then(|positions| positions.get(slot).copied()),
                3..=5 => attribution.get(slot - 3).copied().flatten(),
                6 => name,
                _ => detail,
            }),
        }
    }

    pub(super) fn covers(&self, document: &[u8], content: usize) -> bool {
        std::ptr::eq(self.document, document) && self.content.value() == content
    }

    pub(super) fn producer_position(&self) -> Option<SourcePosition> {
        self.positions.get(0)
    }

    pub(super) fn text_position(&self, path: &[&str]) -> Option<(SourcePosition, usize)> {
        let (slot, max_bytes) = match path {
            ["producer", "name"] => (1, ProducerNameKind::MAX_BYTES),
            ["producer", "version"] => (2, ProducerVersionKind::MAX_BYTES),
            ["attribution", "client"] => (3, ClientKind::MAX_BYTES),
            ["attribution", "author"] => (4, AuthorKind::MAX_BYTES),
            ["attribution", "llm", "model"] => (5, ModelKind::MAX_BYTES),
            ["value", "name"] => (6, SymbolNameKind::MAX_BYTES),
            ["detail"] => (7, EvidenceDetailKind::MAX_BYTES),
            _ => return None,
        };
        Some((self.positions.get(slot)?, max_bytes))
    }

    pub(in crate::codec) const fn plain_text_read_bytes() -> usize {
        size_of::<Option<(SourcePosition, usize)>>()
            + size_of::<Option<&str>>()
            + size_of::<std::iter::Take<std::slice::Iter<'_, u8>>>()
            + size_of::<Result<&str, std::str::Utf8Error>>()
            + size_of::<(&[u8], usize, &Self)>()
    }

    /// Retained state of a direct scan from an already located source position.
    pub(in crate::codec) const fn plain_text_at_bytes() -> usize {
        let scan =
            size_of::<std::iter::Take<std::slice::Iter<'_, u8>>>() + size_of::<Option<usize>>();
        let decoding = size_of::<Result<&str, std::str::Utf8Error>>() + size_of::<usize>();
        let phase = if scan > decoding { scan } else { decoding };
        // The bounded iterator retires before the borrowed UTF-8 check.
        size_of::<(&[u8], SourcePosition, usize)>() + size_of::<&[u8]>() + phase
    }

    /// Borrows only the original unescaped spelling. Other spellings use the checked lexer.
    pub(super) fn text_at(
        &self,
        position: SourcePosition,
        max_bytes: usize,
    ) -> Option<&'source str> {
        Self::plain_text_at(self.document, position, max_bytes)
    }

    pub(in crate::codec) fn plain_text_at(
        document: &'source [u8],
        position: SourcePosition,
        max_bytes: usize,
    ) -> Option<&'source str> {
        let body = document.get(position.value()..)?.strip_prefix(b"\"")?;
        let extent = body.len().min(max_bytes.saturating_add(1));
        super::source_text::plain_string_body(body.get(..extent)?)
    }
}
