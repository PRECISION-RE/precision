use std::ops::Range;

use super::replay_token::ReplayToken;

/// Borrowed token and its validated structural position.
pub(super) struct ReplayEvent<'source> {
    pub(super) span: Range<usize>,
    pub(super) token: ReplayToken<'source>,
    pub(super) member_name: bool,
    pub(super) depth: usize,
}

impl<'source> From<super::SourceEvent<'source>> for ReplayEvent<'source> {
    fn from(event: super::SourceEvent<'source>) -> Self {
        Self {
            span: event.span,
            token: ReplayToken::Original(event.token),
            member_name: event.member_name,
            depth: event.depth,
        }
    }
}

impl<'source> From<super::CheckedSourceEvent<'source>> for ReplayEvent<'source> {
    fn from(event: super::CheckedSourceEvent<'source>) -> Self {
        Self {
            span: event.span,
            token: ReplayToken::Checked(event.token),
            member_name: event.member_name,
            depth: event.depth,
        }
    }
}
