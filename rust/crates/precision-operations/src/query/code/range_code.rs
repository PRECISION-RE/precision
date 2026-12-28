use precision_binary_model::VirtualAddress;
use precision_pass_host::PassBudget;

use super::CodeListing;
use super::code_describer::{CodeDescriber, CodePage};
use super::code_walk::CodeWalk;
use super::union_walk::Streams;
use crate::query::{CodeError, QueryError, QueryView};

impl QueryView {
    /// One page of the code between `first` and `last`, of at most `limit` instructions above `after`.
    ///
    /// The instructions are those with a byte in the range, of every file-backed stretch of it.
    /// Every block and every claimed range is decoded from its start, so a range reads the instructions its
    /// functions read.
    /// The bytes neither holds are decoded from what stands before them, and from `first` when it lies in them.
    ///
    /// # Errors
    ///
    /// [`CodeError::Refused`] for a range without a byte in the file, and [`CodeError::Stopped`] for the stop of
    /// the query's budget.
    pub fn range_code(
        &self,
        first: VirtualAddress,
        last: VirtualAddress,
        after: Option<VirtualAddress>,
        limit: usize,
        budget: &mut PassBudget<'_>,
    ) -> Result<CodeListing, CodeError> {
        let overlay = self.overlay(budget)?;
        let claimed = overlay.claimed().intersecting(first, last).copied();
        let streams = Streams::new(self.report().index().blocks(), claimed);
        let walk = CodeWalk::new(self, [(first, last)], streams);
        if !walk.reaches(first) {
            return Err(QueryError::RangeWithoutFileBytes { first, last }.into());
        }
        let describer = CodeDescriber::new(self, &overlay, budget)?;
        let page = CodePage { after, limit };
        Ok(CodeListing {
            function: None,
            lines: describer.lines(&walk, page, budget)?,
        })
    }
}
