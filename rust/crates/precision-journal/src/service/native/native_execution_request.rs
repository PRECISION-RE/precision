use precision_binary_model::VirtualAddress;
use precision_loader::HostedInput;

use super::NativeProviders;
use crate::{ArbitrationSnapshot, ProducerCapability};

/// Actual hosted input, coherent snapshot and configuration for native execution.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub struct NativeExecutionRequest<'a> {
    /// Bytes and image from the accepted loader invocation.
    pub loaded: &'a HostedInput,
    /// Snapshot issued by this Journal.
    pub snapshot: &'a ArbitrationSnapshot,
    /// Implementations used by both discovery and qualification.
    pub providers: NativeProviders<'a>,
    /// Explicit candidate roots from the request.
    pub additional_entries: &'a [VirtualAddress],
    /// Minimum length used by candidate string discovery.
    pub minimum_string_characters: u32,
    /// Complete native recipe when preparing a qualified namespace.
    pub capability: Option<&'a ProducerCapability>,
}
