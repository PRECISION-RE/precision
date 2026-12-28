use precision_binary_model::{InputIdentity, VirtualAddress};

/// The analysis whose stored report answers a query.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub struct ReportParameters<'a> {
    /// Input the analysis read.
    pub input: InputIdentity,
    /// Explicit candidate roots of the analysis.
    pub additional_entries: &'a [VirtualAddress],
    /// Minimum string length of the analysis.
    pub minimum_string_characters: u32,
}
