/// Number of encoded cookie-offset words preceding SEH4 scope records.
pub const SEH4_COOKIE_WORDS: usize = 4;
/// Number of encoded words in an x86 enclosing/filter/handler scope record.
pub const SEH_SCOPE_RECORD_WORDS: usize = 3;
/// Word position of the filter field of a scope record, after the enclosing level.
pub const SEH_FILTER_WORD: usize = 1;
/// Word position of the handler field of a scope record, after the filter.
pub const SEH_HANDLER_WORD: usize = 2;
/// Terminal enclosing level of the SEH4 runtime traversal.
pub const SEH4_TOPMOST_TRY_LEVEL: i32 = -2;
/// Terminal previous try level of the SEH3 runtime chain, which ends at `TRYLEVEL_END`.
pub const SEH3_TOPMOST_TRY_LEVEL: i32 = -1;
/// `TryLevel` byte offset from the previous-handler link in the x86 registration record.
pub const SEH_X86_TRY_LEVEL_OFFSET: i32 = 12;
/// Bytes of one little-endian encoded word of a scope record.
pub(crate) const SEH_WORD_BYTES: usize = size_of::<u32>();
/// Bytes of one scope record, which is the encoded words of its layout; SEH3 and SEH4 share it.
pub const SEH_SCOPE_RECORD_BYTES: usize = SEH_SCOPE_RECORD_WORDS * SEH_WORD_BYTES;
/// Bytes of the SEH4 header that precedes the scope records: its encoded cookie words.
pub const SEH4_HEADER_BYTES: usize = SEH4_COOKIE_WORDS * SEH_WORD_BYTES;
/// Runtime handler that the SEH3 layout belongs to.
pub(crate) const SEH3_HANDLER_SYMBOL: &[u8] = b"__except_handler3";
/// Frame prolog that the SEH3 layout belongs to.
pub(crate) const SEH3_PROLOG_SYMBOL: &[u8] = b"__SEH_prolog";
/// Runtime handler that the SEH4 layout belongs to.
pub(crate) const SEH4_HANDLER_SYMBOL: &[u8] = b"__except_handler4";
/// Frame prolog that the SEH4 layout belongs to.
pub(crate) const SEH4_PROLOG_SYMBOL: &[u8] = b"__SEH_prolog4";
/// Guarded frame prolog that the SEH4 layout belongs to.
pub(crate) const SEH4_PROLOG_GS_SYMBOL: &[u8] = b"__SEH_prolog4_GS";
