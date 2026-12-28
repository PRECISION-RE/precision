use std::ops::Range;

/// A checked borrowed token and its role in the validated grammar.
#[derive(Debug, bon::Builder)]
pub struct CheckedSourceEvent<'source> {
    /// Exact token start and immediate post-token endpoint.
    pub span: Range<usize>,
    /// Borrowed checked token.
    pub token: justjson::CheckedToken<'source>,
    /// Whether the string names an object member.
    pub member_name: bool,
    /// Open containers surrounding this token.
    pub depth: usize,
}
