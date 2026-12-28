use super::canonical_sink::CanonicalSink;

/// Comparison of a canonical form with the bytes of a record, made as the form is written.
///
/// A difference is kept until the end, so that an invalid value written after it is still refused.
#[derive(Debug)]
pub(in crate::codec) struct Verification<'record> {
    /// Bytes of the record that no written byte has matched yet.
    expected: &'record [u8],
    differs: bool,
}

impl<'record> Verification<'record> {
    /// Comparison with `record`, from its first byte.
    pub(in crate::codec) const fn new(record: &'record [u8]) -> Self {
        Self {
            expected: record,
            differs: false,
        }
    }

    /// Whether the written form is exactly the record.
    pub(in crate::codec) const fn matches(&self) -> bool {
        !self.differs && self.expected.is_empty()
    }
}

impl CanonicalSink for Verification<'_> {
    fn accept(&mut self, bytes: &[u8]) {
        if self.differs {
            return;
        }
        match self.expected.strip_prefix(bytes) {
            Some(rest) => self.expected = rest,
            None => self.differs = true,
        }
    }
}
