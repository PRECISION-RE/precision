use crate::DecodedText;

pub(super) struct UntraversedText(pub(super) usize);

impl DecodedText for UntraversedText {
    fn utf8_len(&self) -> usize {
        self.0
    }

    fn characters(&self) -> impl Iterator<Item = char> {
        std::iter::from_fn(|| panic!("length refusal must precede character traversal"))
    }
}
