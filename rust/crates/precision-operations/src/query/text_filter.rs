use precision_pass_host::{PassBudget, PassStop};

use super::TextPattern;

/// What a search keeps a text by.
#[derive(Debug, Clone)]
pub enum TextFilter<'a> {
    /// Case-sensitive text it contains.
    Literal(&'a str),
    /// Regular expression it matches.
    Pattern(Box<TextPattern>),
}

impl TextFilter<'_> {
    /// Whether the filter keeps `text`.
    ///
    /// # Errors
    ///
    /// The stop of the query's budget.
    pub fn keeps(&self, text: &str, budget: &PassBudget<'_>) -> Result<bool, PassStop> {
        match self {
            Self::Literal(literal) => Ok(text.contains(literal)),
            Self::Pattern(pattern) => pattern.matches(text, budget),
        }
    }
}
