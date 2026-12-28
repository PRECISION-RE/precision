/// Layout of the text a kind accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextShape {
    /// One line: no control character, no surrounding whitespace.
    SingleLine,
    /// Several lines: line feeds and tabs allowed, no other control character.
    MultiLine,
}
