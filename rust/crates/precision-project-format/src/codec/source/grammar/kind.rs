use justjson::parser::Token;

use super::SourceKind;

pub(super) const fn kind(token: &Token<'_>) -> SourceKind {
    match token {
        Token::Null => SourceKind::Null,
        Token::Bool(_) => SourceKind::Boolean,
        Token::String(_) => SourceKind::String,
        Token::Number(_) => SourceKind::Number,
        Token::Object => SourceKind::Object,
        Token::ObjectEnd => SourceKind::ObjectEnd,
        Token::Array => SourceKind::Array,
        Token::ArrayEnd => SourceKind::ArrayEnd,
        Token::Colon => SourceKind::Colon,
        Token::Comma => SourceKind::Comma,
    }
}
