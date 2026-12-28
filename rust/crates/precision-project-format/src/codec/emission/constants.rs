/// Canonical JSON punctuation and literal tokens.
pub(super) const OPEN_OBJECT: &[u8] = b"{";
pub(super) const CLOSE_OBJECT: &[u8] = b"}";
pub(super) const OPEN_ARRAY: &[u8] = b"[";
pub(super) const CLOSE_ARRAY: &[u8] = b"]";
pub(super) const COMMA: &[u8] = b",";
pub(super) const COLON: &[u8] = b":";
pub(super) const QUOTE: &[u8] = b"\"";
pub(super) const MINUS: &[u8] = b"-";
pub(super) const TRUE_TOKEN: &[u8] = b"true";
pub(super) const FALSE_TOKEN: &[u8] = b"false";
pub(super) const NULL_TOKEN: &[u8] = b"null";

/// Escape spellings of the characters JSON strings must escape.
pub(super) const ESCAPED_QUOTE: &[u8] = b"\\\"";
pub(super) const ESCAPED_BACKSLASH: &[u8] = b"\\\\";
pub(super) const ESCAPED_BACKSPACE: &[u8] = b"\\b";
pub(super) const ESCAPED_FORM_FEED: &[u8] = b"\\f";
pub(super) const ESCAPED_LINE_FEED: &[u8] = b"\\n";
pub(super) const ESCAPED_CARRIAGE_RETURN: &[u8] = b"\\r";
pub(super) const ESCAPED_TAB: &[u8] = b"\\t";

/// Characters below this code point are written as `\u` escapes unless they have a short spelling.
pub(super) const CONTROL_CHARACTER_LIMIT: u32 = 0x20;
/// Hexadecimal digits of a `\u` escape.
pub(super) const HEX_ESCAPE_DIGITS: usize = 4;
/// Hexadecimal digit spelling for canonical escapes.
pub(super) const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";
/// Bits represented by one hexadecimal digit.
pub(super) const HEX_DIGIT_BITS: usize = 4;
/// Bit mask for one hexadecimal digit.
pub(super) const HEX_DIGIT_MASK: u32 = 0x0f;
/// Unicode escape prefix.
pub(super) const UNICODE_ESCAPE_PREFIX: &[u8] = b"\\u";
/// Largest number of UTF-16 code units one character occupies.
pub(super) const MAX_UTF16_UNITS: usize = 2;
/// Largest number of UTF-8 bytes one character occupies.
pub(super) const MAX_UTF8_BYTES: usize = 4;
