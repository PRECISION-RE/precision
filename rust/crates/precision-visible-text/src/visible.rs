use std::borrow::Cow;
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::LazyLock;

use regex_automata::meta::Regex;

use crate::constants::{
    ESCAPE_CLOSE, ESCAPE_OPEN, UNSEEN_CHARACTERS, UNSEEN_CHARACTERS_AND_BREAKS,
};

/// The set of [`UNSEEN_CHARACTERS`], compiled once.
#[expect(
    clippy::expect_used,
    reason = "the pattern is a constant of this crate, which the tests of this file compile"
)]
static UNSEEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(UNSEEN_CHARACTERS).expect("the constant pattern compiles"));

/// The set of [`UNSEEN_CHARACTERS_AND_BREAKS`], compiled once.
#[expect(
    clippy::expect_used,
    reason = "the pattern is a constant of this crate, which the tests of this file compile"
)]
static UNSEEN_AND_BREAKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(UNSEEN_CHARACTERS_AND_BREAKS).expect("the constant pattern compiles")
});

/// `text` with each unseen character written as an escape of its code point, such as `⟨U+200B⟩`.
/// A run of one character is written once with its count, such as `⟨U+200B x3⟩`.
///
/// Tab and newlines stay, for a reader that shows them as such.
/// The character that opens an escape is one of the set, so what a reader sees stands for one text only.
#[must_use]
pub fn visible(text: &str) -> Cow<'_, str> {
    escaped(&UNSEEN, text)
}

/// [`visible`] with tab and newlines written as escapes too, for a text that must stay on its line, such as a
/// name in a listing of one row each.
#[must_use]
pub fn visible_on_one_line(text: &str) -> Cow<'_, str> {
    escaped(&UNSEEN_AND_BREAKS, text)
}

/// `text` with each character of `unseen` written as an escape of its code point, a run of one character once.
fn escaped<'a>(unseen: &Regex, text: &'a str) -> Cow<'a, str> {
    let character_at = |range: Range<usize>| text.get(range).and_then(|found| found.chars().next());
    let mut written = String::new();
    let mut copied = 0;
    let mut matches = unseen.find_iter(text).peekable();
    while let Some(first) = matches.next() {
        let Some(character) = character_at(first.range()) else {
            continue;
        };
        let mut end = first.end();
        let mut count = 1_usize;
        while let Some(next) = matches
            .next_if(|next| next.start() == end && character_at(next.range()) == Some(character))
        {
            end = next.end();
            count = count.saturating_add(1);
        }
        written.push_str(text.get(copied..first.start()).unwrap_or_default());
        escape(&mut written, character, count);
        copied = end;
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    written.push_str(text.get(copied..).unwrap_or_default());
    Cow::Owned(written)
}

/// Appends the escape of `count` occurrences of `character`.
fn escape(written: &mut String, character: char, count: usize) {
    // Writing to a string cannot fail.
    let _ = write!(written, "{ESCAPE_OPEN}U+{:04X}", u32::from(character));
    if count > 1 {
        let _ = write!(written, " x{count}");
    }
    written.push(ESCAPE_CLOSE);
}

#[cfg(test)]
mod tests {
    use super::{visible, visible_on_one_line};

    #[test]
    fn a_text_a_reader_sees_whole_is_unchanged() {
        for text in [
            "",
            "GetProcAddress",
            "tab\there\r\n",
            "café 日本語 (x) \"q\"",
        ] {
            assert_eq!(visible(text), text);
        }
    }

    #[test]
    fn invisible_and_direction_changing_characters_are_written_out() {
        for (character, escape) in [
            ('\u{0}', "⟨U+0000⟩"),
            ('\u{1b}', "⟨U+001B⟩"),
            ('\u{7f}', "⟨U+007F⟩"),
            ('\u{85}', "⟨U+0085⟩"),
            ('\u{ad}', "⟨U+00AD⟩"),
            ('\u{200b}', "⟨U+200B⟩"),
            ('\u{200f}', "⟨U+200F⟩"),
            ('\u{2028}', "⟨U+2028⟩"),
            ('\u{202e}', "⟨U+202E⟩"),
            ('\u{2066}', "⟨U+2066⟩"),
            ('\u{3164}', "⟨U+3164⟩"),
            ('\u{fe0f}', "⟨U+FE0F⟩"),
            ('\u{feff}', "⟨U+FEFF⟩"),
            ('\u{e0041}', "⟨U+E0041⟩"),
            ('\u{27e8}', "⟨U+27E8⟩"),
        ] {
            for write in [visible, visible_on_one_line] {
                assert_eq!(
                    write(&format!("a{character}b")),
                    format!("a{escape}b"),
                    "{escape}"
                );
            }
        }
    }

    #[test]
    fn a_text_that_must_stay_on_its_line_writes_out_its_breaks_too() {
        assert_eq!(
            visible_on_one_line("a\tb\r\nc"),
            "a⟨U+0009⟩b⟨U+000D⟩⟨U+000A⟩c"
        );
    }

    #[test]
    fn a_run_of_one_character_is_written_once_with_its_count() {
        let hidden = format!("a{}b", "\u{ad}".repeat(9000));
        assert_eq!(visible(&hidden), "a⟨U+00AD x9000⟩b");
        assert_eq!(
            visible("\u{200b}\u{200b}\u{202e}\u{200b}x\u{200b}⟨⟨"),
            "⟨U+200B x2⟩⟨U+202E⟩⟨U+200B⟩x⟨U+200B⟩⟨U+27E8 x2⟩"
        );
        assert_eq!(visible_on_one_line("\r\n\n\n"), "⟨U+000D⟩⟨U+000A x3⟩");
    }

    #[test]
    fn a_text_that_imitates_an_escape_cannot_be_taken_for_one() {
        assert_eq!(visible("⟨U+200B⟩"), "⟨U+27E8⟩U+200B⟩");
    }
}
