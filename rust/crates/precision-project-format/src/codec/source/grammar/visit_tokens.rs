use std::error::Error;
use std::ops::{ControlFlow, Range};

use precision_resource_bounds::{ResourceAdmission, ScopedMemory};

use super::container_state::ContainerState;
use super::expectation_for::expectation_for;
use super::frame_stack::FrameStack;
use super::{Expectation, SourceKind, SourceMode};
use crate::codec::{GrammarError, SourceError};

/// One token with its span, whether it names a member, and the nesting depth it is read at.
type TokenEvent<T> = (Range<usize>, T, bool, usize);

pub(super) fn visit_tokens<A, V, C, T>(
    source_len: usize,
    memory: &ScopedMemory<'_, A>,
    mode: SourceMode,
    mut next: impl FnMut() -> Result<Option<(Range<usize>, T)>, SourceError<A::Error, V, C>>,
    kind: impl Fn(&T) -> SourceKind,
    mut visitor: impl FnMut(
        Range<usize>,
        T,
        bool,
        usize,
    ) -> Result<ControlFlow<()>, SourceError<A::Error, V, C>>,
) -> Result<Range<usize>, SourceError<A::Error, V, C>>
where
    A: ResourceAdmission + ?Sized,
    V: Error + 'static,
    C: Error + 'static,
{
    let mut frames = FrameStack::new(memory);
    let mut start = None;
    loop {
        let (span, token, member_name, depth) =
            next_token_event(source_len, &mut frames, &mut next, &kind)?;
        let offset = span.start;
        let first = *start.get_or_insert(offset);
        let end = span.end;
        match visitor(span, token, member_name, depth)? {
            ControlFlow::Continue(()) => {}
            ControlFlow::Break(()) => return Err(SourceError::Stopped { offset }),
        }
        if frames.len() == 0 {
            check_document_end::<A, V, C, T>(mode, &mut next, &kind)?;
            return Ok(first..end);
        }
    }
}

fn next_token_event<A, V, C, T>(
    source_len: usize,
    frames: &mut FrameStack<'_, '_, A>,
    next: &mut impl FnMut() -> Result<Option<(Range<usize>, T)>, SourceError<A::Error, V, C>>,
    kind: &impl Fn(&T) -> SourceKind,
) -> Result<TokenEvent<T>, SourceError<A::Error, V, C>>
where
    A: ResourceAdmission + ?Sized,
    V: Error + 'static,
    C: Error + 'static,
{
    let Some((span, token)) = next()? else {
        return Err(GrammarError::builder()
            .offset(source_len)
            .expected(expectation_for(frames.current()))
            .found(SourceKind::End)
            .build()
            .into());
    };
    let offset = span.start;
    let expected = expectation_for(frames.current());
    let found = kind(&token);
    let role = frames.advance(found).ok_or_else(|| {
        GrammarError::builder()
            .offset(offset)
            .expected(expected)
            .found(found)
            .build()
    })?;
    let member_name = matches!(role, super::token_role::TokenRole::MemberName);
    let depth = frames.len();
    if matches!(role, super::token_role::TokenRole::Value) {
        match found {
            SourceKind::Array => frames.push(ContainerState::ArrayFirst, offset)?,
            SourceKind::Object => frames.push(ContainerState::ObjectFirst, offset)?,
            SourceKind::Null | SourceKind::Boolean | SourceKind::String | SourceKind::Number => {}
            _ => {
                return Err(GrammarError::builder()
                    .offset(offset)
                    .expected(expected)
                    .found(found)
                    .build()
                    .into());
            }
        }
    }
    Ok((span, token, member_name, depth))
}

fn check_document_end<A, V, C, T>(
    mode: SourceMode,
    next: &mut impl FnMut() -> Result<Option<(Range<usize>, T)>, SourceError<A::Error, V, C>>,
    kind: &impl Fn(&T) -> SourceKind,
) -> Result<(), SourceError<A::Error, V, C>>
where
    A: ResourceAdmission + ?Sized,
    V: Error + 'static,
    C: Error + 'static,
{
    if matches!(mode, SourceMode::Document)
        && let Some((span, token)) = next()?
    {
        return Err(GrammarError::builder()
            .offset(span.start)
            .expected(Expectation::End)
            .found(kind(&token))
            .build()
            .into());
    }
    Ok(())
}
