//! The characters that are not seen and the marks of their escape.

/// The characters a reader cannot see or that reorder what it reads: controls, format characters, line and
/// paragraph separators and the default ignorable characters, the direction controls and the tag characters
/// among them.
/// The character that opens an escape is one of the set, so an escape is read one way only.
/// Tab and the two newlines are not in it.
pub(crate) const UNSEEN_CHARACTERS: &str =
    r"[[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\x{27E8}]--[\t\n\r]]";

/// The set of [`UNSEEN_CHARACTERS`] with tab and the two newlines, which move what follows them.
pub(crate) const UNSEEN_CHARACTERS_AND_BREAKS: &str =
    r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\x{27E8}]";

/// Opens an escape of a character.
pub const ESCAPE_OPEN: char = '\u{27E8}';

/// Closes an escape of a character.
pub const ESCAPE_CLOSE: char = '\u{27E9}';
