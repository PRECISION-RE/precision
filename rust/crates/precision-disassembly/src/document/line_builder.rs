use super::DocumentError;
use crate::tokens::{SemanticToken, TokenType};
use precision_pass_host::PassBudget;

/// One line of text under construction with the tokens of the pieces appended to it.
pub(super) struct LineBuilder<'budget, 'context> {
    line: u32,
    text: String,
    column: u32,
    tokens: &'budget mut Vec<SemanticToken>,
    budget: &'budget mut PassBudget<'context>,
}

#[bon::bon]
impl<'budget, 'context> LineBuilder<'budget, 'context> {
    #[builder]
    pub(super) fn new(
        line: u32,
        tokens: &'budget mut Vec<SemanticToken>,
        budget: &'budget mut PassBudget<'context>,
    ) -> Self {
        Self {
            line,
            text: String::new(),
            column: 0,
            tokens,
            budget,
        }
    }

    /// Admits `bytes` of a text before it is built.
    pub(super) fn admit(&mut self, bytes: usize) -> Result<(), DocumentError> {
        self.budget.charge_payload(bytes)?;
        Ok(())
    }

    /// Appends `text` that carries no token.
    pub(super) fn plain(&mut self, text: &str) -> Result<(), DocumentError> {
        let column = self
            .column
            .checked_add(utf16_length(text)?)
            .ok_or(DocumentError::ColumnOverflow)?;
        self.budget.charge_payload(text.len())?;
        self.text.push_str(text);
        self.column = column;
        Ok(())
    }

    /// Appends `text` as one token of `token_type`.
    pub(super) fn token(&mut self, token_type: TokenType, text: &str) -> Result<(), DocumentError> {
        let length = utf16_length(text)?;
        let column = self
            .column
            .checked_add(length)
            .ok_or(DocumentError::ColumnOverflow)?;
        self.budget.charge_payload(size_of::<SemanticToken>())?;
        self.budget.charge_payload(text.len())?;
        self.tokens.push(SemanticToken {
            line: self.line,
            start: self.column,
            length,
            token_type: token_type.index(),
            modifiers: 0,
        });
        self.text.push_str(text);
        self.column = column;
        Ok(())
    }

    pub(super) fn finish(self) -> String {
        self.text
    }
}

/// Length of `text` in UTF-16 code units, the unit of LSP positions.
fn utf16_length(text: &str) -> Result<u32, DocumentError> {
    u32::try_from(text.encode_utf16().count()).map_err(DocumentError::Position)
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::ResourceBounds;

    #[test]
    fn column_overflow_refuses_text_before_retention() {
        let bounds = ResourceBounds::default();
        let context =
            precision_fixtures::checked_pass_context(&bounds, PassBudget::resource_declarations());
        let mut budget = PassBudget::new(&context);
        let mut tokens = Vec::new();
        let mut line = LineBuilder::builder()
            .line(0)
            .tokens(&mut tokens)
            .budget(&mut budget)
            .build();
        line.column = u32::MAX;
        assert!(matches!(
            line.plain("a"),
            Err(DocumentError::ColumnOverflow)
        ));
        assert_eq!(line.text, "");
        assert_eq!(line.tokens.as_slice(), [] as [SemanticToken; 0]);
    }
}
