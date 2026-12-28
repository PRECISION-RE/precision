use super::constants::{SEH_SCOPE_RECORD_BYTES, SEH_SCOPE_RECORD_WORDS};

/// One SEH3 or SEH4 scope record in the coordinates of its table: encoded words, with pointers left to the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EncodedScopeRecord {
    /// Record index within its table.
    pub index: u32,
    /// Previous try level, the index of the enclosing record or the layout's terminal.
    pub enclosing_level: i32,
    /// Encoded filter word, zero for a `__finally` record.
    pub filter: u32,
    /// Encoded handler word.
    pub handler: u32,
}

impl EncodedScopeRecord {
    /// A record from its index, enclosing level and encoded words.
    #[must_use]
    pub const fn new(index: u32, enclosing_level: i32, filter: u32, handler: u32) -> Self {
        Self {
            index,
            enclosing_level,
            filter,
            handler,
        }
    }

    /// The record from its index and its words in the order the layout encodes them.
    #[must_use]
    pub fn from_words(index: u32, words: [u32; SEH_SCOPE_RECORD_WORDS]) -> Self {
        let [enclosing, filter, handler] = words;
        Self::new(index, enclosing.cast_signed(), filter, handler)
    }

    /// Whether the record has no filter, which marks a `__finally` scope.
    #[must_use]
    pub const fn is_finally(&self) -> bool {
        self.filter == 0
    }
}

/// The three little-endian words of one encoded scope record, in layout order.
pub(crate) fn words_of_bytes(
    record: &[u8; SEH_SCOPE_RECORD_BYTES],
) -> [u32; SEH_SCOPE_RECORD_WORDS] {
    let [l0, l1, l2, l3, f0, f1, f2, f3, h0, h1, h2, h3] = *record;
    [
        u32::from_le_bytes([l0, l1, l2, l3]),
        u32::from_le_bytes([f0, f1, f2, f3]),
        u32::from_le_bytes([h0, h1, h2, h3]),
    ]
}
