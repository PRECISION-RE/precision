/// Immutable decoded text with an exact UTF-8 byte length.
pub trait DecodedText {
    /// Byte length of the complete decoded character sequence.
    fn utf8_len(&self) -> usize;

    /// Complete decoded characters, identical on every traversal.
    fn characters(&self) -> impl Iterator<Item = char>;
}

impl DecodedText for str {
    fn utf8_len(&self) -> usize {
        self.len()
    }

    fn characters(&self) -> impl Iterator<Item = char> {
        self.chars()
    }
}
