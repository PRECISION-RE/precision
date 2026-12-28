use std::fmt;
use std::str::FromStr;

use super::journal_span_error::JournalSpanError;

/// The first and the last journal entry a checkpoint covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct JournalSpan {
    first: u64,
    last: u64,
}

impl JournalSpan {
    /// The entries from `first` to `last`, both included.
    #[must_use]
    pub const fn new(first: u64, last: u64) -> Self {
        Self { first, last }
    }

    /// First entry.
    #[must_use]
    pub const fn first(&self) -> u64 {
        self.first
    }

    /// Last entry.
    #[must_use]
    pub const fn last(&self) -> u64 {
        self.last
    }
}

impl fmt::Display for JournalSpan {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}-{}", self.first, self.last)
    }
}

impl FromStr for JournalSpan {
    type Err = JournalSpanError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (first, last) = text.split_once('-').ok_or(JournalSpanError)?;
        let canonical = |digits: &str| {
            let value: u64 = digits.parse().map_err(|_| JournalSpanError)?;
            (value.to_string() == digits)
                .then_some(value)
                .ok_or(JournalSpanError)
        };
        Ok(Self::new(canonical(first)?, canonical(last)?))
    }
}

#[cfg(test)]
mod tests {
    use super::JournalSpan;

    #[test]
    fn a_span_is_written_first_dash_last_and_read_back() {
        let span = JournalSpan::new(3, 17);
        assert_eq!(span.to_string(), "3-17");
        assert_eq!("3-17".parse::<JournalSpan>().unwrap(), span);
    }

    #[test]
    fn malformed_spans_are_refused() {
        for text in ["", "3", "3-", "-3", "a-b", "03-4", "3--4", "3-4-5", "+3-4"] {
            assert!(text.parse::<JournalSpan>().is_err(), "{text}");
        }
    }
}
