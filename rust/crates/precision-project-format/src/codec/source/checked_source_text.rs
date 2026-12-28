use std::ops::ControlFlow;
use std::{convert::Infallible, fmt, num::NonZeroU16};

use precision_bounded_text::{TextKind, accepts_characters, character_predicate_workspace_bytes};
use precision_wire_model::{CharacterVisitor, WireCharacters};

pub(super) struct CheckedSourceText<'source, 'checkpoint> {
    pub(super) text: justjson::CheckedString<'source>,
    pub(super) checkpoint: &'checkpoint dyn Fn() -> ControlFlow<()>,
}

pub(super) struct BorrowedCheckedSourceText<'token, 'source, 'checkpoint> {
    pub(super) text: &'token justjson::CheckedString<'source>,
    pub(super) checkpoint: &'checkpoint dyn Fn() -> ControlFlow<()>,
}

impl fmt::Debug for BorrowedCheckedSourceText<'_, '_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BorrowedCheckedSourceText")
            .finish_non_exhaustive()
    }
}

impl WireCharacters for BorrowedCheckedSourceText<'_, '_, '_> {
    fn utf8_len(&self) -> usize {
        self.text.decoded_len()
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        visit_checked_characters(self.text, self.checkpoint, visitor)
    }
}

impl fmt::Debug for CheckedSourceText<'_, '_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CheckedSourceText")
            .finish_non_exhaustive()
    }
}

impl WireCharacters for CheckedSourceText<'_, '_> {
    fn utf8_len(&self) -> usize {
        self.text.decoded_len()
    }

    fn visit_characters(&self, visitor: &mut CharacterVisitor<'_>) -> ControlFlow<()> {
        visit_checked_characters(&self.text, self.checkpoint, visitor)
    }
}

fn visit_checked_characters(
    text: &justjson::CheckedString<'_>,
    checkpoint: &dyn Fn() -> ControlFlow<()>,
    visitor: &mut CharacterVisitor<'_>,
) -> ControlFlow<()> {
    text.visit_characters(
        &mut || super::checked_replay::checkpoint_result(checkpoint),
        &mut |character| visitor(character),
    )
    .unwrap_or(ControlFlow::Break(()))
}

pub(in crate::codec) const fn checked_text_validation_workspace_bytes() -> usize {
    character_predicate_workspace_bytes()
        + size_of::<&justjson::CheckedString<'_>>()
        + size_of::<Result<ControlFlow<()>, Infallible>>()
        + size_of::<&mut CharacterVisitor<'_>>()
        + size_of::<bool>()
}

fn observe_checked_text<K: TextKind>(
    text: &justjson::CheckedString<'_>,
    mut observe: impl FnMut(char),
) -> bool {
    accepts_characters::<K>(text.decoded_len(), |visitor| {
        text.visit_characters(&mut || Ok::<(), Infallible>(()), &mut |character| {
            let accepted = visitor(character);
            if accepted.is_continue() {
                observe(character);
            }
            accepted
        })
        .unwrap_or_else(|never| match never {})
    })
}

pub(in crate::codec) const fn checked_text_spelling_workspace_bytes() -> usize {
    let matching = size_of::<Option<&[u8]>>()
        + size_of::<&mut Option<&[u8]>>()
        + size_of::<(&mut &[u8], &[u8])>()
        + size_of::<Result<(), ()>>();
    let writing = size_of::<Option<&[u8]>>()
        + size_of::<u32>()
        + char::MAX_LEN_UTF8
        + size_of::<std::iter::Enumerate<std::slice::IterMut<'_, u8>>>();
    checked_text_validation_workspace_bytes()
        + matching
        + writing
        + size_of::<(bool, Option<NonZeroU16>)>()
}

/// Verifies the original JSON spelling while applying the declared text validation.
pub(in crate::codec) fn accepts_checked_text_spelling<K: TextKind>(
    text: &justjson::CheckedString<'_>,
    token: &[u8],
) -> (bool, Option<NonZeroU16>) {
    let mut body = token
        .strip_prefix(b"\"")
        .and_then(|body| body.strip_suffix(b"\""));
    let accepted = observe_checked_text::<K>(text, |character| {
        let Some(original) = body.as_mut() else {
            return;
        };
        let matched = crate::codec::emission::write_canonical_json_character(
            character,
            |bytes| -> Result<(), ()> {
                *original = original.strip_prefix(bytes).ok_or(())?;
                Ok(())
            },
        );
        if matched.is_err() {
            body = None;
        }
    });
    let width = if accepted && body.is_some_and(<[u8]>::is_empty) {
        u16::try_from(token.len()).ok().and_then(NonZeroU16::new)
    } else {
        None
    };
    (accepted, width)
}

/// Selects a decoded member name while retaining the original decoder checkpoint.
pub(in crate::codec) fn checked_name_index(
    text: justjson::CheckedString<'_>,
    names: &[&str],
    checkpoint: &dyn Fn() -> ControlFlow<()>,
) -> Result<Option<usize>, ()> {
    for (index, expected) in names.iter().enumerate() {
        if text.decoded_len() != expected.len() {
            continue;
        }
        let mut characters = expected.chars();
        let matched = text.visit_characters(
            &mut || match checkpoint() {
                ControlFlow::Continue(()) => Ok(()),
                ControlFlow::Break(()) => Err(()),
            },
            &mut |character| {
                if characters.next() == Some(character) {
                    ControlFlow::Continue(())
                } else {
                    ControlFlow::Break(())
                }
            },
        )?;
        if matched.is_continue() && characters.next().is_none() {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn original_canonical_spelling_distinguishes_equal_decoded_text() {
        for (bytes, canonical) in [
            (br#""mcp\"agent""#.as_slice(), true),
            (br#""mcp\u0022agent""#.as_slice(), false),
            ("\"é\"".as_bytes(), true),
            (br#""\u00e9""#.as_slice(), false),
        ] {
            let mut tokenizer = justjson::parser::Tokenizer::for_json_bytes(bytes);
            let (_, justjson::CheckedToken::String(text)) = tokenizer
                .next_checked_with_span(&mut || Ok::<(), ()>(()))
                .unwrap()
                .unwrap()
            else {
                panic!("expected a complete string");
            };
            let (accepted, width) =
                accepts_checked_text_spelling::<precision_attribution::ClientKind>(&text, bytes);
            assert!(accepted);
            assert_eq!(
                width.map(|extent| usize::from(extent.get())),
                canonical.then_some(bytes.len())
            );
        }
    }

    #[test]
    fn checkpoint_stop_precedes_the_next_decoded_character() {
        let mut tokenizer = justjson::parser::Tokenizer::for_json_bytes(b"\"a\\u0062c\"");
        let (_, justjson::CheckedToken::String(text)) = tokenizer
            .next_checked_with_span(&mut || Ok::<(), ()>(()))
            .unwrap()
            .unwrap()
        else {
            panic!("expected string");
        };
        let calls = Cell::new(0);
        let checkpoint = || {
            calls.set(calls.get() + 1);
            if calls.get() == 3 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        let source = CheckedSourceText {
            text,
            checkpoint: &checkpoint,
        };
        let mut characters = String::new();
        assert!(
            source
                .visit_characters(&mut |character| {
                    characters.push(character);
                    ControlFlow::Continue(())
                })
                .is_break()
        );
        assert_eq!(source.utf8_len(), 3);
        assert_eq!(characters, "ab");
    }
}
