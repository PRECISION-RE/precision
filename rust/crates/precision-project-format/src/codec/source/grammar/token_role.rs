#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TokenRole {
    Value,
    MemberName,
    Punctuation,
}
