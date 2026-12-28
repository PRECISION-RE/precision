use std::error::Error;
use std::ops::{ControlFlow, Range};

use precision_resource_bounds::{ResourceAdmission, ScopedMemory};

use super::{CheckedSourceEvent, SourceKind, SourceMode};
use crate::codec::SourceError;

/// Visits one JSON value while checking the caller's original stop during token scans.
///
/// # Errors
/// Original checkpoint, lexical, grammar, admission, allocator or visitor failure.
pub fn visit_checked_source<'source, A, V, C>(
    source: &'source [u8],
    memory: &ScopedMemory<'_, A>,
    mode: SourceMode,
    checkpoint: &mut impl FnMut() -> Result<(), C>,
    visitor: &mut impl FnMut(CheckedSourceEvent<'source>) -> Result<ControlFlow<()>, V>,
) -> Result<Range<usize>, SourceError<A::Error, V, C>>
where
    A: ResourceAdmission + ?Sized,
    V: Error + 'static,
    C: Error + 'static,
{
    visit_checked_source_from(source, memory, mode, None, checkpoint, visitor)
}

pub(in crate::codec::source) fn visit_checked_source_from<'source, A, V, C>(
    source: &'source [u8],
    memory: &ScopedMemory<'_, A>,
    mode: SourceMode,
    mut resume: Option<super::ContainerResume>,
    checkpoint: &mut impl FnMut() -> Result<(), C>,
    visitor: &mut impl FnMut(CheckedSourceEvent<'source>) -> Result<ControlFlow<()>, V>,
) -> Result<Range<usize>, SourceError<A::Error, V, C>>
where
    A: ResourceAdmission + ?Sized,
    V: Error + 'static,
    C: Error + 'static,
{
    let base = match mode {
        SourceMode::Document => 0,
        SourceMode::Subvalue { offset } => offset,
    };
    let base = resume.as_ref().map_or(base, |opening| opening.span.end);
    let Some(bytes) = source.get(base..) else {
        return Err(SourceError::InvalidOffset {
            offset: base,
            length: source.len(),
        });
    };
    let mut tokenizer = justjson::parser::Tokenizer::for_json_bytes(bytes);
    super::visit_tokens::visit_tokens(
        source.len(),
        memory,
        mode,
        || {
            if let Some(opening) = resume.take() {
                let token = if opening.object {
                    justjson::CheckedToken::Object
                } else {
                    justjson::CheckedToken::Array
                };
                return Ok(Some((opening.span, token)));
            }
            let next = tokenizer.next_checked_with_span(checkpoint);
            next.map_err(|error| match error {
                justjson::CheckedTokenError::Lexical(source) => SourceError::Lexical {
                    offset: base + source.offset(),
                    source,
                },
                justjson::CheckedTokenError::Checkpoint(source) => SourceError::Checkpoint {
                    offset: base + tokenizer.offset(),
                    source,
                },
            })
            .map(|next| next.map(|(span, token)| ((base + span.start)..(base + span.end), token)))
        },
        |token: &justjson::CheckedToken<'source>| SourceKind::from(token),
        |span, token, member_name, depth| {
            let offset = span.start;
            visitor(
                CheckedSourceEvent::builder()
                    .span(span)
                    .token(token)
                    .member_name(member_name)
                    .depth(depth)
                    .build(),
            )
            .map_err(|source| SourceError::Visitor { offset, source })
        },
    )
}
