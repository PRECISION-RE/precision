/// Source representation required before typed model conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SourceContract {
    /// Direct source decoder operations.
    #[default]
    Direct,
    /// Format-prepared representation before input-ordered acquisition.
    Staged,
    /// Completely acquired intermediate-value decoder operations.
    Buffered,
}
