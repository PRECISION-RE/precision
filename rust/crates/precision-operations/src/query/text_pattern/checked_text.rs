use precision_pass_host::PassBudget;
use regex_cursor::Cursor;

/// Bytes a simulated search reads between two checks of the query's budget.
///
/// Each byte costs up to the states of the pattern, so the interval is shorter than the automaton's.
pub(super) const BYTES_PER_PIECE: usize = 256;

/// A text handed to a search in pieces, which ends where the budget of the query stops it.
pub(super) struct CheckedText<'text, 'budget, 'context> {
    text: &'text str,
    start: usize,
    end: usize,
    budget: &'budget PassBudget<'context>,
}

impl<'text, 'budget, 'context> CheckedText<'text, 'budget, 'context> {
    pub(super) fn new(text: &'text str, budget: &'budget PassBudget<'context>) -> Self {
        Self {
            text,
            start: 0,
            end: text.floor_char_boundary(BYTES_PER_PIECE),
            budget,
        }
    }
}

impl Cursor for CheckedText<'_, '_, '_> {
    fn chunk(&self) -> &[u8] {
        self.text
            .as_bytes()
            .get(self.start..self.end)
            .unwrap_or_default()
    }

    fn advance(&mut self) -> bool {
        if self.end == self.text.len() || self.budget.checkpoint().is_err() {
            return false;
        }
        self.start = self.end;
        self.end = self.text.floor_char_boundary(self.start + BYTES_PER_PIECE);
        true
    }

    fn backtrack(&mut self) -> bool {
        if self.start == 0 {
            return false;
        }
        self.end = self.start;
        self.start = self
            .text
            .ceil_char_boundary(self.end.saturating_sub(BYTES_PER_PIECE));
        true
    }

    fn total_bytes(&self) -> Option<usize> {
        Some(self.text.len())
    }

    fn offset(&self) -> usize {
        self.start
    }
}
