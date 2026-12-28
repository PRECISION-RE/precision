use super::{Seh4Registration, Seh4ScopeTable, SehHandlerCall, SehStateWrite};
use bon::Builder;
use serde::{Deserialize, Serialize};

/// Frame-owned SEH4 scope hypotheses with actual state and handler-call evidence.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct Seh4Function {
    /// Typed frame registration; function boundaries remain hypotheses.
    pub registration: Seh4Registration,
    /// Header and indexed scope ancestry reached from observed states.
    pub table: Seh4ScopeTable,
    /// Frame-local assignments ordered by instruction address.
    pub state_writes: Vec<SehStateWrite>,
    /// Actual common-runtime calls ordered by instruction address.
    pub handler_calls: Vec<SehHandlerCall>,
}
