use precision_binary_model::{InputIdentity, VirtualAddress};

/// Validated native request without caller-controlled producer authority.
#[derive(Debug, bon::Builder)]
pub(crate) struct NativeParameters {
    pub input: InputIdentity,
    pub additional_entries: Vec<VirtualAddress>,
    pub minimum_string_characters: u32,
}
