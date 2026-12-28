use std::ops::{ControlFlow, Range};
use std::{convert::Infallible, error::Error};

use justjson::parser::Tokenizer;
use precision_resource_bounds::ResourceAdmission;

use super::kind::kind;
use super::{SourceEvent, SourceMode};
use crate::codec::SourceError;
use precision_resource_bounds::ScopedMemory;

/// Visits one JSON value using library token spans and admitted iterative container state.
///
/// Cancellation is observed between tokens; a single token scan has no interruption callback.
/// Subvalue traversal returns the immediate value endpoint without reading a sibling.
///
/// # Errors
/// Distinct lexical, grammar, admission, allocator, caller and explicit-stop causes.
pub fn visit_source<'source, A, V>(
    source: &'source [u8],
    memory: &ScopedMemory<'_, A>,
    mode: SourceMode,
    visitor: &mut impl FnMut(SourceEvent<'source>) -> Result<ControlFlow<()>, V>,
) -> Result<Range<usize>, SourceError<A::Error, V>>
where
    A: ResourceAdmission + ?Sized,
    V: Error + 'static,
{
    visit_source_from(source, memory, mode, None, visitor)
}

pub(in crate::codec::source) fn visit_source_from<'source, A, V>(
    source: &'source [u8],
    memory: &ScopedMemory<'_, A>,
    mode: SourceMode,
    resume: Option<super::ContainerResume>,
    visitor: &mut impl FnMut(SourceEvent<'source>) -> Result<ControlFlow<()>, V>,
) -> Result<Range<usize>, SourceError<A::Error, V>>
where
    A: ResourceAdmission + ?Sized,
    V: Error + 'static,
{
    visit_source_reporting_from(source, memory, mode, resume, &mut |event| {
        let offset = event.span.start;
        visitor(event).map_err(|source| SourceError::Visitor { offset, source })
    })
}

/// Relays a source refusal selected by the grammar observer at its original offset.
pub(in crate::codec) fn visit_source_reporting<'source, A>(
    source: &'source [u8],
    memory: &ScopedMemory<'_, A>,
    mode: SourceMode,
    visitor: &mut impl FnMut(
        SourceEvent<'source>,
    ) -> Result<ControlFlow<()>, SourceError<A::Error, Infallible>>,
) -> Result<Range<usize>, SourceError<A::Error, Infallible>>
where
    A: ResourceAdmission + ?Sized,
{
    visit_source_reporting_from(source, memory, mode, None, visitor)
}

fn visit_source_reporting_from<'source, A, V>(
    source: &'source [u8],
    memory: &ScopedMemory<'_, A>,
    mode: SourceMode,
    mut resume: Option<super::ContainerResume>,
    visitor: &mut impl FnMut(SourceEvent<'source>) -> Result<ControlFlow<()>, SourceError<A::Error, V>>,
) -> Result<Range<usize>, SourceError<A::Error, V>>
where
    A: ResourceAdmission + ?Sized,
    V: Error + 'static,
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
    let mut tokenizer = Tokenizer::for_json_bytes(bytes);
    super::visit_tokens::visit_tokens(
        source.len(),
        memory,
        mode,
        || {
            if let Some(opening) = resume.take() {
                let token = if opening.object {
                    justjson::parser::Token::Object
                } else {
                    justjson::parser::Token::Array
                };
                return Ok(Some((opening.span, token)));
            }
            tokenizer
                .next_with_span()
                .transpose()
                .map_err(|source| SourceError::Lexical {
                    offset: base + source.offset(),
                    source,
                })
                .map(|next| {
                    next.map(|(span, token)| ((base + span.start)..(base + span.end), token))
                })
        },
        kind,
        |span, token, member_name, depth| {
            visitor(
                SourceEvent::builder()
                    .span(span)
                    .token(token)
                    .member_name(member_name)
                    .depth(depth)
                    .build(),
            )
        },
    )
}
