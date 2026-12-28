/// Canonical bytes for one native magnitude and its possible sign byte.
pub(super) const INLINE_CAPACITY: usize = size_of::<u64>() + 1;

/// Minimal signed bytes with inline storage and an unbounded heap fallback.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum IntegerBytes {
    Inline {
        bytes: [u8; INLINE_CAPACITY],
        length: u8,
    },
    Heap(Vec<u8>),
}

impl IntegerBytes {
    /// Owns an already normalized nonempty signed representation.
    pub(super) fn from_canonical(bytes: &[u8]) -> Self {
        let mut inline = [0; INLINE_CAPACITY];
        match (inline.get_mut(..bytes.len()), u8::try_from(bytes.len())) {
            (Some(head), Ok(length)) => {
                head.copy_from_slice(bytes);
                Self::Inline {
                    bytes: inline,
                    length,
                }
            }
            _ => Self::Heap(bytes.to_vec()),
        }
    }

    /// Canonical signed big-endian bytes.
    #[expect(
        clippy::indexing_slicing,
        reason = "an inline length never exceeds the inline capacity"
    )]
    pub(super) fn as_slice(&self) -> &[u8] {
        match self {
            Self::Inline { bytes, length } => &bytes[..usize::from(*length)],
            Self::Heap(bytes) => bytes,
        }
    }
}
