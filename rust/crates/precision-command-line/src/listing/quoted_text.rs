use precision_visible_text::visible_on_one_line;

/// `text` between quotes on one line, every character of it seen.
///
/// Its own quotes and backslashes are escaped, so it ends where it shows its end.
pub(super) fn quoted(text: &str) -> String {
    let delimited = text.replace('\\', r"\\").replace('"', r#"\""#);
    format!("\"{}\"", visible_on_one_line(&delimited))
}

#[cfg(test)]
mod tests {
    use super::quoted;

    #[test]
    fn a_quoted_text_keeps_its_end() {
        assert_eq!(quoted("a\"b\\c\n"), r#""a\"b\\c⟨U+000A⟩""#);
    }
}
