use super::{Seh4Registration, SehHandlerCall, SehScopeError, SehStateWrite};
use bon::Builder;
use serde::{Deserialize, Serialize};

/// Per-frame structural refusal retaining the registration and its decoded observations.
#[derive(Debug, Builder, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SehMetadataDiagnostic {
    /// Frame candidate whose scope recovery was refused.
    pub registration: Seh4Registration,
    /// Exact structural cause with the underlying mapping source.
    pub cause: SehScopeError,
    /// Observed state writes, including a malformed state if present.
    pub state_writes: Vec<SehStateWrite>,
    /// Handler calls supporting the format hypothesis.
    pub handler_calls: Vec<SehHandlerCall>,
}
