use std::convert::Infallible;
use std::error::Error;
use std::ops::{ControlFlow, Range};

use justjson::parser::Tokenizer;

use super::checked_checkpoint_stop::CheckedCheckpointStop;
use crate::codec::SourceError;

/// A replayed token and the source span it occupies.
type SpannedToken<'source> = (Range<usize>, ReplayToken<'source>);

/// A lexical token from the original or checkpointed traversal.
pub(super) enum ReplayToken<'source> {
    Original(justjson::parser::Token<'source>),
    Checked(justjson::CheckedToken<'source>),
}

/// One checked string and its exact quoted slice in the original document.
#[derive(Clone, Copy)]
pub(in crate::codec) struct ObservedCheckedString<'source> {
    spelling: &'source [u8],
    text: justjson::CheckedString<'source>,
}

impl<'source> ObservedCheckedString<'source> {
    pub(in crate::codec) fn from_event(
        document: &'source [u8],
        event: &super::CheckedSourceEvent<'source>,
    ) -> Option<Self> {
        let justjson::CheckedToken::String(text) = &event.token else {
            return None;
        };
        Some(Self {
            spelling: document.get(event.span.clone())?,
            text: *text,
        })
    }

    pub(super) fn covers(&self, document: &[u8], offset: usize) -> bool {
        offset
            .checked_add(self.spelling.len())
            .and_then(|end| document.get(offset..end))
            .is_some_and(|spelling| std::ptr::eq(self.spelling, spelling))
    }

    pub(super) const fn text_ref(&self) -> &justjson::CheckedString<'source> {
        &self.text
    }

    pub(super) const fn lexical_workspace_bytes(checkpoint: usize) -> usize {
        // The largest intermediate is the borrowed surrogate prefix.
        let selector = size_of::<Option<&[u8]>>();
        size_of::<(&Self, usize)>()
            + checkpoint
            + size_of::<(usize, usize)>()
            + selector
            + size_of::<Option<ControlFlow<()>>>()
    }

    /// Repeats the original lexical checkpoints on the already checked slice.
    /// A high surrogate and its proved low surrogate occupy one lexical step.
    pub(super) fn recheck_lexical(
        &self,
        start: usize,
        mut checkpoint: impl FnMut(usize) -> ControlFlow<()>,
    ) -> Option<ControlFlow<()>> {
        if checkpoint(start).is_break() {
            return Some(ControlFlow::Break(()));
        }
        let quote = self.spelling.len().checked_sub(1)?;
        let mut cursor = 1;
        while cursor < quote {
            if checkpoint(start + cursor).is_break() {
                return Some(ControlFlow::Break(()));
            }
            let byte = *self.spelling.get(cursor)?;
            let width = if byte == b'\\' {
                match self.spelling.get(cursor + 1).copied() {
                    Some(b'u') => {
                        let high = self
                            .spelling
                            .get(cursor + 2..cursor + 4)
                            .is_some_and(is_high_surrogate);
                        if high { 12 } else { 6 }
                    }
                    Some(_) => 2,
                    None => return None,
                }
            } else {
                byte.leading_ones().max(1) as usize
            };
            cursor += width;
        }
        if cursor != quote || self.spelling.get(quote) != Some(&b'"') {
            return None;
        }
        if checkpoint(start + quote).is_break() {
            return Some(ControlFlow::Break(()));
        }
        Some(checkpoint(start + self.spelling.len()))
    }
}

fn is_high_surrogate(prefix: &[u8]) -> bool {
    matches!(
        prefix,
        [b'd' | b'D', b'8' | b'9' | b'a' | b'A' | b'b' | b'B']
    )
}

type CheckedLexed<'source> = Result<
    Option<(Range<usize>, justjson::CheckedToken<'source>)>,
    justjson::CheckedTokenError<CheckedCheckpointStop>,
>;
type CheckedStringReply<'source, Admission> = Result<
    Option<justjson::CheckedString<'source>>,
    SourceError<Admission, Infallible, CheckedCheckpointStop>,
>;

/// Live lexer and original failure storage for one selected string.
pub(super) const fn checked_string_replay_bytes<Admission: Error + 'static>() -> usize {
    let lexing = size_of::<Tokenizer<'_, false>>() + size_of::<CheckedLexed<'_>>();
    let refusing = size_of::<Tokenizer<'_, false>>()
        + size_of::<CheckedStringReply<'_, Admission>>()
        + size_of::<usize>();
    let phase = if lexing > refusing { lexing } else { refusing };
    phase + size_of::<(&[u8], usize, &dyn Fn() -> ControlFlow<()>)>()
}

/// Replays an original checked text occurrence, with its tokenizer's exact stops.
pub(super) fn replay_checked_string_at<'source, Admission: Error + 'static>(
    source: &'source [u8],
    offset: usize,
    checkpoint: &dyn Fn() -> ControlFlow<()>,
) -> CheckedStringReply<'source, Admission> {
    let bytes = source.get(offset..).ok_or(SourceError::InvalidOffset {
        offset,
        length: source.len(),
    })?;
    let mut tokenizer = Tokenizer::for_json_bytes(bytes);
    let parsed = tokenizer.next_checked_with_span(&mut || {
        super::checked_replay::checkpoint_result(checkpoint).map_err(|()| CheckedCheckpointStop)
    });
    match parsed {
        Ok(Some((span, justjson::CheckedToken::String(text)))) if span.start == 0 => Ok(Some(text)),
        Ok(_) => Ok(None),
        Err(justjson::CheckedTokenError::Lexical(source)) => Err(SourceError::Lexical {
            offset: offset + source.offset(),
            source,
        }),
        Err(justjson::CheckedTokenError::Checkpoint(source)) => Err(SourceError::Checkpoint {
            offset: offset + tokenizer.offset(),
            source,
        }),
    }
}

/// Replays one token at its original offset under the supplied lexical checkpoint.
pub(super) fn replay_token_at<'source, Admission: Error + 'static>(
    source: &'source [u8],
    offset: usize,
    checkpoint: Option<&dyn Fn() -> ControlFlow<()>>,
) -> Result<Option<SpannedToken<'source>>, SourceError<Admission, Infallible, CheckedCheckpointStop>>
{
    let bytes = source.get(offset..).ok_or(SourceError::InvalidOffset {
        offset,
        length: source.len(),
    })?;
    let mut tokenizer = Tokenizer::for_json_bytes(bytes);
    let (span, token) = if let Some(checkpoint) = checkpoint {
        match tokenizer.next_checked_with_span(&mut || {
            super::checked_replay::checkpoint_result(checkpoint).map_err(|()| CheckedCheckpointStop)
        }) {
            Ok(Some((span, token))) => (span, ReplayToken::Checked(token)),
            Ok(None) => return Ok(None),
            Err(justjson::CheckedTokenError::Lexical(source)) => {
                return Err(SourceError::Lexical {
                    offset: offset + source.offset(),
                    source,
                });
            }
            Err(justjson::CheckedTokenError::Checkpoint(source)) => {
                return Err(SourceError::Checkpoint {
                    offset: offset + tokenizer.offset(),
                    source,
                });
            }
        }
    } else {
        match tokenizer.next_with_span() {
            Some(Ok((span, token))) => (span, ReplayToken::Original(token)),
            None => return Ok(None),
            Some(Err(source)) => {
                return Err(SourceError::Lexical {
                    offset: offset + source.offset(),
                    source,
                });
            }
        }
    };
    Ok(Some(((offset + span.start)..(offset + span.end), token)))
}

impl ReplayToken<'_> {
    pub(super) fn kind(&self) -> super::SourceKind {
        match self {
            Self::Original(token) => super::SourceKind::from(token),
            Self::Checked(token) => super::SourceKind::from(token),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, io};

    use super::*;

    #[test]
    fn observed_string_rechecks_only_the_original_token_positions() {
        let cases = [
            r#"{"name":""}"#.as_bytes(),
            r#"{"name":"aé€𐐀\"\\\/\b\f\n\r\t\u0061\uD801\uDC00\udbff\udfff"}"#.as_bytes(),
        ];
        let offset = br#"{"name":"#.len();
        for source in cases {
            let calls = Cell::new(0);
            let observe = || {
                calls.set(calls.get() + 1);
                ControlFlow::Continue(())
            };
            let Some((span, ReplayToken::Checked(justjson::CheckedToken::String(text)))) =
                replay_token_at::<io::Error>(source, offset, Some(&observe)).unwrap()
            else {
                panic!("original tokenizer did not expose the test string");
            };
            let witness = ObservedCheckedString {
                spelling: &source[span],
                text,
            };
            assert!(witness.covers(source, offset));
            #[expect(
                clippy::unnecessary_to_owned,
                reason = "the witness covers its own buffer, never an equal copy of it"
            )]
            {
                assert!(!witness.covers(&source.to_vec(), offset));
            }
            assert!(!witness.covers(source, offset + 1));
            let mut positions = Vec::new();
            assert!(
                witness
                    .recheck_lexical(offset, |position| {
                        positions.push(position);
                        ControlFlow::Continue(())
                    })
                    .unwrap()
                    .is_continue()
            );
            assert_eq!(positions.len(), calls.get());
            for (index, position) in positions.into_iter().enumerate() {
                calls.set(0);
                let stop = || {
                    calls.set(calls.get() + 1);
                    if calls.get() == index + 1 {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                };
                assert!(matches!(
                    replay_token_at::<io::Error>(source, offset, Some(&stop)),
                    Err(SourceError::Checkpoint { offset, .. }) if offset == position
                ));
            }
        }
    }

    #[test]
    fn checked_string_replay_preserves_original_stop_locations() {
        let prefix = br#"{"name":"#;
        let source = br#"{"name":"quote\"slash\\ and \uD801\uDC00"}"#;
        let offset = prefix.len();
        let calls = Cell::new(0);
        let count = || {
            calls.set(calls.get() + 1);
            ControlFlow::Continue(())
        };
        let Some((_, ReplayToken::Checked(justjson::CheckedToken::String(original)))) =
            replay_token_at::<io::Error>(source, offset, Some(&count)).unwrap()
        else {
            panic!("original checked string was not selected");
        };
        let checkpoints = calls.replace(0);
        let selected = replay_checked_string_at::<io::Error>(source, offset, &count)
            .unwrap()
            .expect("the compact replay selects the same string");
        assert_eq!(calls.get(), checkpoints);
        let decode = |text: justjson::CheckedString<'_>| {
            let mut decoded = String::new();
            let flow = text
                .visit_characters(&mut || Ok::<(), Infallible>(()), &mut |character| {
                    decoded.push(character);
                    ControlFlow::Continue(())
                })
                .unwrap();
            assert!(flow.is_continue());
            decoded
        };
        assert_eq!(decode(original), decode(selected));

        for stop in 1..=checkpoints {
            let stop_at = || {
                calls.set(calls.get() + 1);
                if calls.get() == stop {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            };
            calls.set(0);
            let Err(SourceError::Checkpoint {
                offset: original, ..
            }) = replay_token_at::<io::Error>(source, offset, Some(&stop_at))
            else {
                panic!("original replay did not report the checkpoint");
            };
            assert_eq!(calls.get(), stop);
            calls.set(0);
            assert!(matches!(
                replay_checked_string_at::<io::Error>(source, offset, &stop_at),
                Err(SourceError::Checkpoint { offset, .. }) if offset == original
            ));
            assert_eq!(calls.get(), stop);
        }
    }
}
