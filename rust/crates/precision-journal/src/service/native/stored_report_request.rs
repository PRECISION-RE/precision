use precision_binary_model::VirtualAddress;
use precision_loader::HostedInput;

use super::{NativeProviders, StoredReportIdentity};
use crate::ArbitrationSnapshot;

/// The analysis whose stored report a read asks for.
#[derive(Debug, Clone, Copy, bon::Builder)]
pub struct StoredReportRequest<'a> {
    /// Bytes and image from the accepted loader invocation.
    pub loaded: &'a HostedInput,
    /// Snapshot issued by this Journal, supplying the facts the analysis consumes.
    pub snapshot: &'a ArbitrationSnapshot,
    /// Implementations the analysis runs with.
    pub providers: NativeProviders<'a>,
    /// Explicit candidate roots of the analysis.
    pub additional_entries: &'a [VirtualAddress],
    /// Minimum string length of the analysis.
    pub minimum_string_characters: u32,
    /// Identity of a report the caller already holds decoded.
    pub held: Option<&'a StoredReportIdentity>,
    /// Whether the read only tells if the held report is current, without reading a stored report.
    #[builder(default)]
    pub held_only: bool,
}
