use bon::Builder;
use precision_cpp::{RttiClass, VirtualTable};

use super::MsvcMetadataDiagnostic;

/// Deterministic MSVC metadata candidates and per-candidate refusals.
#[derive(Debug, Default, Builder)]
pub struct MsvcMetadataRecovery {
    /// Typed registration hypotheses, including frames without corroborated scope recovery.
    #[builder(default)]
    pub seh_registrations: Vec<crate::Seh4Registration>,
    /// Frame-owned SEH4 scope hypotheses ordered by frame entry.
    #[builder(default)]
    pub seh_functions: Vec<crate::Seh4Function>,
    /// Separate structural scope refusals ordered by frame entry.
    #[builder(default)]
    pub seh_diagnostics: Vec<crate::SehMetadataDiagnostic>,
    /// Compiler exception descriptors ordered by metadata address.
    #[builder(default)]
    pub exception_functions: Vec<precision_cpp::ExceptionFunction>,
    /// `_ThrowInfo` records ordered by address, each with its catchable types.
    #[builder(default)]
    pub throw_infos: Vec<precision_cpp::ThrowInfo>,
    /// Class hierarchy evidence ordered by type and hierarchy descriptor.
    pub classes: Vec<RttiClass>,
    /// Virtual table hypotheses ordered by their first method slot.
    pub virtual_tables: Vec<VirtualTable>,
    /// Malformed recognized metadata, ordered by metadata address.
    pub diagnostics: Vec<MsvcMetadataDiagnostic>,
}
