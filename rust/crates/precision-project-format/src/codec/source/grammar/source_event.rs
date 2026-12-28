use std::ops::Range;

use justjson::parser::Token;

/// Library-associated token and its role in the validated grammar.
#[derive(Debug, bon::Builder)]
pub struct SourceEvent<'source> {
    /// Exact token start and immediate post-token endpoint.
    pub span: Range<usize>,
    /// Borrowed library token.
    pub token: Token<'source>,
    /// Whether the string names an object member.
    pub member_name: bool,
    /// Open containers surrounding this token.
    pub depth: usize,
}
