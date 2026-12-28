use precision_binary_model::VirtualAddress;
use precision_journal::{ArbitrationSnapshot, ProducerCapability};

/// Original loaded image and coherent inputs for hosted native preparation.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub(crate) struct NativeExecutionInput<'a> {
    pub loaded: &'a crate::LoadedInput,
    pub snapshot: &'a ArbitrationSnapshot,
    pub additional_entries: &'a [VirtualAddress],
    pub minimum_string_characters: u32,
    pub capability: Option<&'a ProducerCapability>,
}
