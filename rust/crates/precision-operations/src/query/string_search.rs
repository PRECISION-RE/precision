use std::collections::BTreeSet;

use precision_binary_model::VirtualAddress;
use precision_pass_host::{PassBudget, PassStop};
use precision_static_analysis::{StaticAnalysis, StringEncoding};

use super::{StringMatch, TextFilter};

#[cfg(test)]
mod tests;

/// Which strings of a report a search keeps.
#[derive(Debug, Clone, Default, bon::Builder)]
pub struct StringSearch<'a> {
    /// What the text of a kept string satisfies; absent keeps every text.
    pub filter: Option<TextFilter<'a>>,
    /// Encoding to keep; absent keeps both.
    pub encoding: Option<StringEncoding>,
}

impl StringSearch<'_> {
    /// At most `limit` kept strings after `after`, ordered by address and then encoding.
    ///
    /// The order key of a string is its address and encoding, which the report never repeats.
    ///
    /// # Errors
    ///
    /// The stop of the query's budget.
    pub fn matches<'report>(
        &self,
        report: &'report StaticAnalysis,
        after: Option<(VirtualAddress, StringEncoding)>,
        limit: usize,
        budget: &PassBudget<'_>,
    ) -> Result<Vec<StringMatch<'report>>, PassStop> {
        let mut candidates: Vec<_> = report
            .strings
            .iter()
            .filter(|candidate| {
                after.is_none_or(|last| (candidate.address, candidate.encoding) > last)
            })
            .filter(|candidate| {
                self.encoding
                    .is_none_or(|encoding| candidate.encoding == encoding)
            })
            .collect();
        candidates.sort_unstable_by_key(|candidate| (candidate.address, candidate.encoding));
        let mut kept = Vec::new();
        for candidate in candidates {
            if kept.len() == limit {
                break;
            }
            budget.checkpoint()?;
            if let Some(filter) = &self.filter
                && !filter.keeps(&candidate.text, budget)?
            {
                continue;
            }
            kept.push(StringMatch {
                address: candidate.address,
                encoding: candidate.encoding,
                text: &candidate.text,
                referencing_instructions: candidate
                    .references
                    .iter()
                    .map(|reference| reference.source)
                    .collect::<BTreeSet<_>>()
                    .len() as u64,
            });
        }
        Ok(kept)
    }
}
