use super::{AnalysisDiagnostic, ControlFlowEdge, FunctionCandidate};
use bon::Builder;
use serde::{Deserialize, Serialize};

/// Deterministic recursive analysis; candidates and unresolved evidence remain explicit.
#[derive(Debug, Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaticAnalysis {
    /// Typed registration hypotheses, including frames whose handler format remains uncorroborated.
    #[builder(default)]
    #[serde(default)]
    pub seh_registrations: Vec<precision_msvc::Seh4Registration>,
    /// Frame-owned SEH4 scope hypotheses retained by the original discovery run.
    #[builder(default)]
    #[serde(default)]
    pub seh_functions: Vec<precision_msvc::Seh4Function>,
    /// Per-frame scope refusals preserving original typed causes and observations.
    #[builder(default)]
    #[serde(default)]
    pub seh_diagnostics: Vec<precision_msvc::SehMetadataDiagnostic>,
    /// Candidate call topology; absent when the original report did not retain it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_graph: Option<super::CallGraph>,
    /// Direct-call return-property slots read, including absent declarations.
    #[builder(default)]
    pub function_property_reads: Vec<precision_binary_model::VirtualAddress>,
    /// MSVC exception descriptors with registration, unwind and catch evidence.
    #[builder(default)]
    pub exception_functions: Vec<precision_cpp::ExceptionFunction>,
    /// MSVC throw records, each with the runtime types that can catch the thrown object.
    #[builder(default)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub throw_infos: Vec<precision_cpp::ThrowInfo>,
    /// Candidate functions ordered by entry address.
    pub functions: Vec<FunctionCandidate>,
    /// Nontrivial instruction transfers, including unresolved calls and jumps.
    pub references: Vec<ControlFlowEdge>,
    /// Incomplete and conflicting evidence.
    pub diagnostics: Vec<AnalysisDiagnostic>,
    /// Decoded address evidence reaching mapped bytes.
    #[builder(default)]
    pub data_references: Vec<super::DataReference>,
    /// Terminated strings reached by address evidence.
    #[builder(default)]
    pub strings: Vec<super::StringCandidate>,
    /// Referenced addresses whose bytes read as terminated characters that nothing shows to be a text.
    ///
    /// Most hold numbers. A text in a mixed or unusual writing can be among them.
    #[builder(default)]
    #[serde(default)]
    pub refused_string_count: u64,
    /// Bounded indexed-jump candidates; unresolved indirect edges remain present.
    #[builder(default)]
    pub jump_tables: Vec<super::JumpTable>,
    /// MSVC class hierarchy hypotheses, including flattened base evidence.
    #[builder(default)]
    pub classes: Vec<precision_cpp::RttiClass>,
    /// Candidate method pointer runs with explicit stopping evidence.
    #[builder(default)]
    pub virtual_tables: Vec<precision_cpp::VirtualTable>,
    /// Per-candidate metadata refusals; unrelated candidates remain usable.
    #[builder(default)]
    pub metadata_diagnostics: Vec<precision_msvc::MsvcMetadataDiagnostic>,
}
