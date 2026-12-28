use precision_binary_model::{InputIdentity, VirtualAddress};

use super::ReportParameters;

/// The parameters one kept report was read for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ReportKey {
    input: InputIdentity,
    additional_entries: Vec<VirtualAddress>,
    minimum_string_characters: u32,
}

impl From<ReportParameters<'_>> for ReportKey {
    fn from(parameters: ReportParameters<'_>) -> Self {
        Self {
            input: parameters.input,
            additional_entries: parameters.additional_entries.to_vec(),
            minimum_string_characters: parameters.minimum_string_characters,
        }
    }
}
