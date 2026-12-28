use precision_pass_host::PassBudget;

use super::DocumentError;
use super::constants::{ADDRESS_SEPARATOR, LINE_SEPARATOR, MAX_ADDRESS_DIGITS, MIN_ADDRESS_DIGITS};
use super::instruction_line::append_entry;
use super::line_builder::LineBuilder;
use crate::sweep::SweepEntry;
use crate::tokens::{INTEGERS_PER_TOKEN, SemanticToken, TokenType, encode_relative};

/// The text of a disassembly, one line per sweep entry, with the semantic tokens of its pieces.
///
/// A line reads `address`, two spaces, the mnemonic, a space, then the operands separated by a comma and a space.
/// A byte that starts no instruction reads `db 0xNN` after its address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisassemblyDocument {
    lines: Vec<String>,
    tokens: Vec<SemanticToken>,
    text: String,
    relative_tokens: Vec<u32>,
}

impl DisassemblyDocument {
    /// Complete presentation charged to the sweep's cumulative logical budget.
    ///
    /// # Errors
    ///
    /// Resource exhaustion, a spent deadline or an unrepresentable document position.
    pub fn from_entries(
        entries: &[SweepEntry],
        budget: &mut PassBudget<'_>,
    ) -> Result<Self, DocumentError> {
        let mut lines = Vec::new();
        let mut tokens = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            budget.charge_payload(size_of::<String>())?;
            let line_number = u32::try_from(index).map_err(DocumentError::Position)?;
            let text = line_of(line_number, entry, &mut tokens, budget)?;
            lines.push(text);
        }
        let mut text = String::new();
        for (index, line) in lines.iter().enumerate() {
            if index != 0 {
                budget.charge_payload(LINE_SEPARATOR.len())?;
                text.push_str(LINE_SEPARATOR);
            }
            budget.charge_payload(line.len())?;
            text.push_str(line);
        }
        for _ in &tokens {
            budget.charge_payload(size_of::<[u32; INTEGERS_PER_TOKEN]>())?;
        }
        let relative_tokens = encode_relative(&tokens)?;
        Ok(Self {
            lines,
            tokens,
            text,
            relative_tokens,
        })
    }

    /// The lines, without their terminators.
    #[must_use]
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// The whole text, the lines joined by line feeds.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The tokens at absolute positions, in document order.
    #[must_use]
    pub fn tokens(&self) -> &[SemanticToken] {
        &self.tokens
    }

    /// The tokens in the relative encoding of LSP 3.18.
    #[must_use]
    pub fn relative_tokens(&self) -> &[u32] {
        &self.relative_tokens
    }

    /// Transfers the admitted line and relative-token buffers to their consumer.
    #[must_use]
    pub fn into_lines_and_relative_tokens(self) -> (Vec<String>, Vec<u32>) {
        (self.lines, self.relative_tokens)
    }
}

fn line_of(
    line_number: u32,
    entry: &SweepEntry,
    tokens: &mut Vec<SemanticToken>,
    budget: &mut PassBudget<'_>,
) -> Result<String, DocumentError> {
    let address = entry.address().get();
    budget.check_payload(MAX_ADDRESS_DIGITS)?;
    let address_text = format!("{address:0MIN_ADDRESS_DIGITS$x}");
    budget.charge_payload(address_text.len())?;
    let mut line = LineBuilder::builder()
        .line(line_number)
        .tokens(tokens)
        .budget(budget)
        .build();
    line.token(TokenType::Address, &address_text)?;
    line.plain(ADDRESS_SEPARATOR)?;
    append_entry(&mut line, entry)?;
    Ok(line.finish())
}
