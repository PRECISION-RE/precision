/// Lexical category without an owned copy of the token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// Null literal.
    Null,
    /// Boolean literal.
    Boolean,
    /// Number literal.
    Number,
    /// Validated scalar string.
    String,
    /// Array opening delimiter.
    Array,
    /// Object opening delimiter.
    Object,
    /// Array closing delimiter.
    ArrayEnd,
    /// Object closing delimiter.
    ObjectEnd,
    /// Member separator.
    Colon,
    /// Element or member separator.
    Comma,
    /// End of the borrowed source.
    End,
}

impl From<&justjson::parser::Token<'_>> for SourceKind {
    fn from(token: &justjson::parser::Token<'_>) -> Self {
        super::kind::kind(token)
    }
}

impl From<&justjson::CheckedToken<'_>> for SourceKind {
    fn from(token: &justjson::CheckedToken<'_>) -> Self {
        match token {
            justjson::CheckedToken::Null => Self::Null,
            justjson::CheckedToken::Bool(_) => Self::Boolean,
            justjson::CheckedToken::String(_) => Self::String,
            justjson::CheckedToken::Number(_) => Self::Number,
            justjson::CheckedToken::Object => Self::Object,
            justjson::CheckedToken::ObjectEnd => Self::ObjectEnd,
            justjson::CheckedToken::Array => Self::Array,
            justjson::CheckedToken::ArrayEnd => Self::ArrayEnd,
            justjson::CheckedToken::Colon => Self::Colon,
            justjson::CheckedToken::Comma => Self::Comma,
        }
    }
}
