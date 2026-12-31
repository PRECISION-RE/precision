use std::borrow::Cow;
use std::ops::Deref;

/// The lines of one message of the program.
/// Each line stays one line on the terminal, whatever the records it quotes hold.
///
/// It reads as its lines joined, which tells one message from another.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Report {
    lines: Vec<String>,
    joined: String,
}

impl Report {
    /// A message of these lines, the program's own.
    pub(crate) fn new(lines: Vec<String>) -> Self {
        let joined = lines.join("\n");
        Self { lines, joined }
    }
}

impl Deref for Report {
    type Target = str;

    fn deref(&self) -> &str {
        &self.joined
    }
}

/// What is written as the lines of one failure.
pub(crate) trait Lines {
    fn lines_of_failure(&self) -> Cow<'_, [String]>;
}

impl Lines for Report {
    fn lines_of_failure(&self) -> Cow<'_, [String]> {
        Cow::Borrowed(&self.lines)
    }
}

/// A text alone is one line, its breaks written out.
impl Lines for str {
    fn lines_of_failure(&self) -> Cow<'_, [String]> {
        Cow::Owned(vec![self.to_owned()])
    }
}

impl Lines for String {
    fn lines_of_failure(&self) -> Cow<'_, [String]> {
        self.as_str().lines_of_failure()
    }
}
