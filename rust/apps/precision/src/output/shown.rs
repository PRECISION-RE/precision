//! A message as the terminal is given it: one line, every character of it seen, of a bounded length.
//!
//! A message quotes names, paths and causes that records hold, and a record can come from anyone.

use std::borrow::Cow;

use precision_visible_text::{ESCAPE_CLOSE, ESCAPE_OPEN, visible_on_one_line};

use crate::constants::{MESSAGE_HEAD_CHARACTERS, MESSAGE_TAIL_CHARACTERS};

/// `text` with no character that hides, reorders or drives a terminal, and no break of line.
/// A text above the bound keeps its start and its end.
pub(super) fn shown(text: &str) -> Cow<'_, str> {
    match bounded(text) {
        Cow::Borrowed(text) => visible_on_one_line(text),
        Cow::Owned(cut) => Cow::Owned(cut),
    }
}

/// The start and the end of a text above the bound, each escaped, with the count of what is left out between.
fn bounded(text: &str) -> Cow<'_, str> {
    let count = text.chars().count();
    if count <= MESSAGE_HEAD_CHARACTERS + MESSAGE_TAIL_CHARACTERS {
        return Cow::Borrowed(text);
    }
    let at = |character: usize| {
        text.char_indices()
            .nth(character)
            .map_or(text.len(), |(position, _)| position)
    };
    let (head, rest) = text.split_at(at(MESSAGE_HEAD_CHARACTERS));
    let (_, tail) = text.split_at(at(count - MESSAGE_TAIL_CHARACTERS));
    debug_assert!(rest.ends_with(tail));
    let left_out = count - MESSAGE_HEAD_CHARACTERS - MESSAGE_TAIL_CHARACTERS;
    Cow::Owned(format!(
        "{}{ESCAPE_OPEN}{left_out} characters left out{ESCAPE_CLOSE}{}",
        visible_on_one_line(head),
        visible_on_one_line(tail),
    ))
}

#[cfg(test)]
mod tests {
    use super::shown;
    use crate::constants::{MESSAGE_HEAD_CHARACTERS, MESSAGE_TAIL_CHARACTERS};

    #[test]
    fn what_drives_a_terminal_is_written_out_and_no_line_is_broken() {
        let text = "name\u{1b}[2K\r\u{8}\nwarning: forged\u{202e}\t";
        let shown = shown(text);
        assert!(!shown.chars().any(char::is_control), "{shown}");
        assert!(!shown.contains('\u{202e}'), "{shown}");
        assert!(
            shown.starts_with("name⟨U+001B⟩[2K⟨U+000D⟩⟨U+0008⟩⟨U+000A⟩warning: forged"),
            "{shown}"
        );
    }

    #[test]
    fn an_ordinary_message_is_unchanged() {
        let text = "error: C:\\work\\café 日本語 is not a project";
        assert_eq!(shown(text), text);
    }

    #[test]
    fn a_long_message_keeps_its_start_and_its_end() {
        let long = format!("member {} of the record is unknown", "é".repeat(900_000));
        let shown = shown(&long);
        assert!(shown.starts_with("member é"), "{}", &shown[..32]);
        assert!(shown.ends_with("é of the record is unknown"));
        assert!(shown.contains("characters left out"));
        assert!(shown.chars().count() < MESSAGE_HEAD_CHARACTERS + MESSAGE_TAIL_CHARACTERS + 64);
    }

    #[test]
    fn a_message_at_the_bound_is_whole() {
        let whole = "a".repeat(MESSAGE_HEAD_CHARACTERS + MESSAGE_TAIL_CHARACTERS);
        assert_eq!(shown(&whole), whole);
    }
}
