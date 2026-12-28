use serde::{Deserialize, Serialize};

/// Compiler generation selecting the PE32 `FuncInfo` trailing fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExceptionVersion {
    /// VC6 generation with the common header only.
    Vc6,
    /// VC7 generation with an expected-exception list.
    Vc7,
    /// VC8 generation with exception-model flags.
    Vc8,
}
