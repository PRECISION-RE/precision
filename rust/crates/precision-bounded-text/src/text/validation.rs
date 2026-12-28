use std::ops::ControlFlow;

use super::decoded_text::DecodedText;
use super::error::TextValueError;
use super::text_kind::TextKind;
use super::text_shape::TextShape;

#[cfg(test)]
mod untraversed_text;

/// Whether `character` is a control character that `shape` refuses.
fn refused_control(shape: TextShape, character: char) -> bool {
    match shape {
        TextShape::SingleLine => character.is_control(),
        TextShape::MultiLine => character.is_control() && !matches!(character, '\n' | '\t'),
    }
}

#[derive(Clone, Copy)]
enum TextRejection {
    Empty,
    TooLong,
    ControlCharacter,
    SurroundingWhitespace,
}

impl TextRejection {
    fn into_error<K: TextKind>(self, actual_bytes: usize) -> TextValueError {
        let label = K::LABEL.into();
        match self {
            Self::Empty => TextValueError::Empty { label },
            Self::TooLong => TextValueError::TooLong {
                label,
                max_bytes: K::MAX_BYTES,
                actual_bytes,
            },
            Self::ControlCharacter => TextValueError::ControlCharacter { label },
            Self::SurroundingWhitespace => TextValueError::SurroundingWhitespace { label },
        }
    }
}

/// Owned text admitted by the decoded-text predicate.
pub(super) fn validated_text<K: TextKind>(text: String) -> Result<String, TextValueError> {
    validate_decoded_text::<K>(text.as_str())?;
    Ok(text)
}

/// Validates decoded text without retaining its characters.
///
/// # Errors
///
/// Returns the kind's empty, byte-length, control or edge-whitespace failure, in that order.
pub fn validate_decoded_text<K: TextKind>(
    text: &(impl DecodedText + ?Sized),
) -> Result<(), TextValueError> {
    validate_characters::<K>(text.utf8_len(), |visitor| {
        for character in text.characters() {
            visitor(character)?;
        }
        std::ops::ControlFlow::Continue(())
    })
    .map(|_| ())
}

/// Refuses a byte length the kind cannot admit, before any character is traversed or retained.
///
/// # Errors
///
/// Returns the kind's empty or byte-length refusal.
pub fn validate_byte_length<K: TextKind>(actual_bytes: usize) -> Result<(), TextValueError> {
    inspect_byte_length::<K>(actual_bytes).map_err(|cause| cause.into_error::<K>(actual_bytes))
}

fn inspect_byte_length<K: TextKind>(actual_bytes: usize) -> Result<(), TextRejection> {
    if actual_bytes == 0 {
        return Err(TextRejection::Empty);
    }
    if actual_bytes > K::MAX_BYTES {
        return Err(TextRejection::TooLong);
    }
    Ok(())
}

/// Scratch for the character predicate and its callback, excluding the caller's producer and result.
#[must_use]
pub const fn character_validation_workspace_bytes() -> usize {
    size_of::<(Option<char>, Option<char>, Option<TextValueError>)>()
        + size_of::<(
            &mut Option<char>,
            &mut Option<char>,
            &mut Option<TextValueError>,
        )>()
        + size_of::<&mut dyn FnMut(char) -> ControlFlow<()>>()
        + size_of::<Result<(), TextValueError>>()
        + size_of::<ControlFlow<()>>()
        + size_of::<char>()
}

/// Scratch for the positive character predicate and its callback.
#[must_use]
pub const fn character_predicate_workspace_bytes() -> usize {
    size_of::<(Option<char>, Option<char>, bool)>()
        + size_of::<(&mut Option<char>, &mut Option<char>, &mut bool)>()
        + size_of::<&mut dyn FnMut(char) -> ControlFlow<()>>()
        + size_of::<Result<ControlFlow<()>, TextRejection>>()
        + size_of::<ControlFlow<()>>()
        + size_of::<char>()
}

/// Checks the byte length and complete character stream without building a rejection.
pub fn accepts_characters<K: TextKind>(
    actual_bytes: usize,
    visit: impl FnOnce(&mut dyn FnMut(char) -> ControlFlow<()>) -> ControlFlow<()>,
) -> bool {
    inspect_characters::<K>(actual_bytes, visit).is_ok_and(|outcome| outcome.is_continue())
}

/// Checks the declared text policy for an already decoded value.
pub fn accepts_decoded_text<K: TextKind>(text: &(impl DecodedText + ?Sized)) -> bool {
    accepts_characters::<K>(text.utf8_len(), |visitor| {
        for character in text.characters() {
            visitor(character)?;
        }
        ControlFlow::Continue(())
    })
}

/// Checks a borrowed plain string with the declared bounded-text policy.
#[must_use]
pub fn accepts_plain_text<K: TextKind>(text: &str) -> bool {
    if inspect_byte_length::<K>(text.len()).is_err() {
        return false;
    }
    let mut state = TextPolicy::default();
    for character in text.chars() {
        if state.observe::<K>(character).is_break() {
            return false;
        }
    }
    state.finish::<K>(ControlFlow::Continue(())).is_ok()
}

/// Positive plain-string policy state, including the borrowed string and its iterator.
#[must_use]
pub const fn plain_text_predicate_workspace_bytes() -> usize {
    // The string hands off to its iterator. The iterator has ended when
    // the final policy result is delivered.
    let taking = size_of::<(&str, std::str::Chars<'_>, Result<(), TextRejection>)>();
    let scanning = size_of::<(
        std::str::Chars<'_>,
        TextPolicy,
        &mut TextPolicy,
        char,
        Option<char>,
    )>() + size_of::<ControlFlow<()>>();
    let returning = size_of::<(TextPolicy, Result<ControlFlow<()>, TextRejection>)>();
    let active = if taking > scanning { taking } else { scanning };
    if active > returning {
        active
    } else {
        returning
    }
}

/// Validates a decoded stream with its exact UTF-8 length and caller-controlled visit.
///
/// A producer stop remains a stop. A producer that completes must visit every character.
///
/// # Errors
/// The kind's original empty, length, control-character or surrounding-whitespace rejection.
pub fn validate_characters<K: TextKind>(
    actual_bytes: usize,
    visit: impl FnOnce(&mut dyn FnMut(char) -> std::ops::ControlFlow<()>) -> std::ops::ControlFlow<()>,
) -> Result<std::ops::ControlFlow<()>, TextValueError> {
    inspect_characters::<K>(actual_bytes, visit)
        .map_err(|cause| cause.into_error::<K>(actual_bytes))
}

fn inspect_characters<K: TextKind>(
    actual_bytes: usize,
    visit: impl FnOnce(&mut dyn FnMut(char) -> ControlFlow<()>) -> ControlFlow<()>,
) -> Result<ControlFlow<()>, TextRejection> {
    inspect_byte_length::<K>(actual_bytes)?;
    let mut state = TextPolicy::default();
    let produced = visit(&mut |character| state.observe::<K>(character));
    state.finish::<K>(produced)
}

#[derive(Default)]
struct TextPolicy {
    first: Option<char>,
    last: Option<char>,
    control: bool,
}

impl TextPolicy {
    fn observe<K: TextKind>(&mut self, character: char) -> ControlFlow<()> {
        if self.control || refused_control(K::SHAPE, character) {
            self.control = true;
            return ControlFlow::Break(());
        }
        self.first.get_or_insert(character);
        self.last = Some(character);
        ControlFlow::Continue(())
    }

    fn finish<K: TextKind>(
        self,
        produced: ControlFlow<()>,
    ) -> Result<ControlFlow<()>, TextRejection> {
        if self.control {
            return Err(TextRejection::ControlCharacter);
        }
        if produced.is_continue()
            && K::SHAPE == TextShape::SingleLine
            && (self.first.is_some_and(char::is_whitespace)
                || self.last.is_some_and(char::is_whitespace))
        {
            return Err(TextRejection::SurroundingWhitespace);
        }
        Ok(produced)
    }
}

#[cfg(test)]
mod tests {
    use super::untraversed_text::UntraversedText;
    use super::{
        DecodedText, TextKind, TextShape, TextValueError, accepts_decoded_text,
        validate_decoded_text, validated_text,
    };

    impl DecodedText for [char] {
        fn utf8_len(&self) -> usize {
            self.iter().map(|character| character.len_utf8()).sum()
        }

        fn characters(&self) -> impl Iterator<Item = char> {
            self.iter().copied()
        }
    }

    struct Line;

    impl TextKind for Line {
        const LABEL: &'static str = "line";
        const MAX_BYTES: usize = 8;
        const SHAPE: TextShape = TextShape::SingleLine;
    }

    struct Block;

    impl TextKind for Block {
        const LABEL: &'static str = "block";
        const MAX_BYTES: usize = 16;
        const SHAPE: TextShape = TextShape::MultiLine;
    }

    #[test]
    fn a_plain_text_within_the_limit_is_kept_unchanged() {
        assert_eq!(
            validated_text::<Line>("cli".to_owned()),
            Ok("cli".to_owned())
        );
    }

    #[test]
    fn decoded_views_preserve_owned_validation_and_unicode_edge_semantics() {
        for text in [
            "",
            "plain",
            "a b",
            "éééé",
            "ééééé",
            "a\nb",
            "a\tb",
            "a\r\nb",
            "\u{0} x",
            " x\u{0}",
            "\u{2003}x",
            "x\u{a0}",
            "\u{feff}x",
            "x\u{200b}",
        ] {
            let characters: Vec<_> = text.chars().collect();
            assert_eq!(
                accepts_decoded_text::<Line>(text),
                validate_decoded_text::<Line>(text).is_ok(),
                "{text:?}"
            );
            assert_eq!(
                accepts_decoded_text::<Block>(text),
                validate_decoded_text::<Block>(text).is_ok(),
                "{text:?}"
            );
            assert_eq!(
                validate_decoded_text::<Line>(characters.as_slice()),
                validated_text::<Line>(text.to_owned()).map(|_| ()),
                "single-line decoded text {text:?}"
            );
            assert_eq!(
                validate_decoded_text::<Block>(characters.as_slice()),
                validated_text::<Block>(text.to_owned()).map(|_| ()),
                "multiline decoded text {text:?}"
            );
        }
        for text in ["\u{2003}x", "x\u{a0}"] {
            assert!(matches!(
                validate_decoded_text::<Line>(text),
                Err(TextValueError::SurroundingWhitespace { .. })
            ));
        }
        for text in ["\u{0} x", " x\u{0}"] {
            assert!(matches!(
                validate_decoded_text::<Line>(text),
                Err(TextValueError::ControlCharacter { .. })
            ));
        }
        assert!(validate_decoded_text::<Line>("\u{feff}x").is_ok());
        assert!(validate_decoded_text::<Line>("x\u{200b}").is_ok());
    }

    #[test]
    fn empty_and_oversized_lengths_are_refused_before_character_traversal() {
        assert_eq!(
            validate_decoded_text::<Line>(&UntraversedText(0)),
            Err(TextValueError::Empty {
                label: "line".into()
            })
        );
        assert_eq!(
            validate_decoded_text::<Line>(&UntraversedText(usize::MAX)),
            Err(TextValueError::TooLong {
                label: "line".into(),
                max_bytes: 8,
                actual_bytes: usize::MAX
            })
        );
        assert!(matches!(
            validate_decoded_text::<Line>("\u{0}12345678"),
            Err(TextValueError::TooLong {
                actual_bytes: 9,
                ..
            })
        ));
    }

    #[test]
    fn a_text_exactly_at_the_limit_is_accepted() {
        assert!(validated_text::<Line>("a".repeat(8)).is_ok());
    }

    #[test]
    fn a_text_one_byte_over_the_limit_is_refused_with_both_lengths() {
        assert_eq!(
            validated_text::<Line>("a".repeat(9)),
            Err(TextValueError::TooLong {
                label: "line".into(),
                max_bytes: 8,
                actual_bytes: 9
            })
        );
    }

    #[test]
    fn the_limit_counts_bytes_not_characters() {
        assert!(matches!(
            validated_text::<Line>("é".repeat(5)),
            Err(TextValueError::TooLong { .. })
        ));
    }

    #[test]
    fn an_empty_text_is_refused() {
        assert_eq!(
            validated_text::<Line>(String::new()),
            Err(TextValueError::Empty {
                label: "line".into()
            })
        );
    }

    #[test]
    fn a_line_break_is_refused_on_one_line() {
        assert_eq!(
            validated_text::<Line>("a\nb".to_owned()),
            Err(TextValueError::ControlCharacter {
                label: "line".into()
            })
        );
    }

    #[test]
    fn surrounding_whitespace_is_refused_on_one_line() {
        for text in [" cli", "cli "] {
            assert_eq!(
                validated_text::<Line>(text.to_owned()),
                Err(TextValueError::SurroundingWhitespace {
                    label: "line".into()
                })
            );
        }
    }

    #[test]
    fn inner_whitespace_is_kept() {
        assert!(validated_text::<Line>("a b".to_owned()).is_ok());
    }

    #[test]
    fn line_feeds_and_tabs_are_kept_in_several_lines() {
        assert_eq!(
            validated_text::<Block>("a\n\tb\n".to_owned()),
            Ok("a\n\tb\n".to_owned())
        );
    }

    #[test]
    fn a_carriage_return_or_another_control_character_is_refused_in_several_lines() {
        for text in ["a\r\nb", "a\u{0}b", "a\u{1b}b"] {
            assert_eq!(
                validated_text::<Block>(text.to_owned()),
                Err(TextValueError::ControlCharacter {
                    label: "block".into()
                })
            );
        }
    }
}
