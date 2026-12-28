//! What a change accepts to lose, and what it writes.

/// The two questions a change asks of a content, `None` standing for a file that does not exist.
#[derive(Clone, Copy)]
pub(super) struct Judge<'judge> {
    /// Whether the change may take the place of the content.
    pub(super) admits: &'judge dyn Fn(Option<&[u8]>) -> bool,
    /// Whether the content is what the change writes.
    pub(super) wrote: &'judge dyn Fn(Option<&[u8]>) -> bool,
}

impl Judge<'_> {
    /// Whether the content holds nothing that would be lost with the file that carries it.
    pub(super) fn may_go(self, content: &[u8]) -> bool {
        (self.admits)(Some(content)) || (self.wrote)(Some(content))
    }
}
