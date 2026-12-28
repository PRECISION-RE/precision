use precision_wire_model::SourcePosition;

/// Advances through canonical spellings on the same immutable document.
pub(super) struct CanonicalLiteral<'source> {
    tail: &'source [u8],
    offset: usize,
}

impl<'source> CanonicalLiteral<'source> {
    pub(super) fn new(document: &'source [u8], position: SourcePosition) -> Option<Self> {
        Some(Self {
            tail: document.get(position.value()..)?,
            offset: position.value(),
        })
    }

    pub(super) fn at(&self, position: SourcePosition) -> bool {
        self.offset == position.value()
    }

    pub(super) fn end(&self) -> usize {
        self.offset
    }

    pub(super) fn take(&mut self, literal: &[u8]) -> Option<()> {
        self.tail = self.tail.strip_prefix(literal)?;
        self.offset += literal.len();
        Some(())
    }

    pub(super) fn take_proved(&mut self, spelling: &[u8]) -> Option<()> {
        if !std::ptr::eq(self.tail.get(..spelling.len())?, spelling) {
            return None;
        }
        self.tail = self.tail.get(spelling.len()..)?;
        self.offset += spelling.len();
        Some(())
    }

    pub(super) fn text(&mut self, position: SourcePosition, maximum: usize) -> Option<()> {
        if !self.at(position) {
            return None;
        }
        let body = self.tail.strip_prefix(b"\"")?;
        let body = body.get(..body.len().min(maximum.saturating_add(1)))?;
        let end = body
            .iter()
            .position(|&byte| matches!(byte, b'"' | b'\\' | 0..=0x1f) || !byte.is_ascii())?;
        if body.get(end) != Some(&b'"') {
            return None;
        }
        let width = end + b"\"\"".len();
        self.tail = self.tail.get(width..)?;
        self.offset += width;
        Some(())
    }

    pub(super) const fn text_workspace() -> usize {
        size_of::<(&[u8], std::slice::Iter<'_, u8>, Option<usize>)>()
    }

    pub(super) fn literal_text(&mut self, value: &str) -> Option<()> {
        self.take(b"\"")?;
        self.take(value.as_bytes())?;
        self.take(b"\"")
    }
}
