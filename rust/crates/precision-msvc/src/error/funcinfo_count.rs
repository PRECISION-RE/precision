use serde::{Deserialize, Serialize};

/// The counted field of a `FuncInfo` record whose negative value is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FuncInfoCount {
    /// The number of unwind map entries.
    MaxState,
    /// The number of try block map entries.
    TryBlocks,
    /// The number of handlers of one try block.
    Catches,
    /// The number of expected types of an exception specification.
    SpecificationTypes,
}
