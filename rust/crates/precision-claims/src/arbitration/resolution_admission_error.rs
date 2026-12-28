use std::collections::TryReserveError;

/// A refusal while preparing the original-account resolution.
#[derive(Debug, thiserror::Error)]
pub enum ResolutionAdmissionError<E: std::error::Error + 'static> {
    /// The original account or checkpoint refused the work.
    #[error("resolution preparation was stopped")]
    Stopped(#[source] E),
    /// The allocator refused the admitted backing storage.
    #[error("resolution preparation could not allocate its admitted storage")]
    Allocation(#[source] TryReserveError),
    /// A checked convention storage operation refused its source or replay.
    #[error("convention storage could not be prepared")]
    ConventionStorage(#[source] precision_abi::CheckedStorageError<E>),
    /// A convention support was requested without a contender.
    #[error("convention support has no contender")]
    EmptyConventionContender,
    /// A data type support was requested without a contender.
    #[error("data type support has no contender")]
    EmptyDataTypeContender,
    /// A counted prototype proof was unavailable on replay.
    #[error("prototype evidence has no assertion")]
    EmptyPrototypeEvidence,
    /// A counted data type proof was unavailable on replay.
    #[error("data type evidence has no assertion")]
    EmptyDataTypeEvidence,
    /// The number of fact groups changed during checked replay.
    #[error("fact replay expected {expected} entries but reached {actual}")]
    FactReplay {
        /// Number of admitted fact slots.
        expected: usize,
        /// Number of fact groups reached on replay.
        actual: usize,
    },
    /// A resolved fact could not claim its admitted vector slot.
    #[error("resolved fact exceeds its admitted vector slot")]
    FactSlotAccounting,
    /// A retained constraint support could not claim its admitted vector slot.
    #[error("constraint support exceeds its admitted vector slots")]
    ConstraintSlotAccounting,
    /// A counted constraint support changed during replay.
    #[error("constraint support replay expected {expected} entries but reached {actual}")]
    ConstraintSupportReplay {
        /// Number of supports admitted for replay.
        expected: usize,
        /// Number of supports reached by replay.
        actual: usize,
    },
    /// A convention support could not claim its admitted vector slot.
    #[error("convention support exceeds its admitted vector slots")]
    ConventionSlotAccounting,
    /// A scalar support could not claim its admitted vector slot.
    #[error("scalar support exceeds its admitted vector slots")]
    ScalarSlotAccounting,
    /// The immutable convention support replay changed its counted length.
    #[error("convention support replay expected {expected} claims but reached {actual}")]
    ConventionSupportReplay {
        /// Number of claims admitted for the replay.
        expected: usize,
        /// Number of claims reached by the replay.
        actual: usize,
    },
    /// A counted support identity traversal changed during replay.
    #[error("support identity replay expected {expected} claims but reached {actual}")]
    SupportClaimReplay {
        /// Number of identities admitted for the replay.
        expected: usize,
        /// Number of identities reached by the replay.
        actual: usize,
    },
    /// A counted evidence traversal changed during replay.
    #[error("evidence replay expected {expected} entries but reached {actual}")]
    EvidenceReplay {
        /// Number of entries admitted for replay.
        expected: usize,
        /// Number of entries reached by replay.
        actual: usize,
    },
    /// A counted comment group changed during its immutable traversal.
    #[error(
        "comment selection for {source_class:?} expected {expected} entries but reached {actual}"
    )]
    CommentSelectionMismatch {
        /// Source class of the counted group.
        source_class: crate::SourceClass,
        /// Number of entries counted for the group.
        expected: usize,
        /// Number of entries selected before the inconsistency.
        actual: usize,
    },
    /// Width contests did not correspond to their immutable source slots.
    #[error("type width contest mismatch: expected {expected:?}, found {found:?}")]
    TypeWidthMismatch {
        /// Type whose original width slot comes next, when one remains.
        expected: Option<precision_types::TypeId>,
        /// Type whose constrained width slot comes next, when one remains.
        found: Option<precision_types::TypeId>,
    },
    /// A type property did not identify a type element.
    #[error("type property {fact:?} has no type identity")]
    TypePropertyIdentity {
        /// Property without the required type element.
        fact: crate::FactKey,
    },
    /// A type graph was not strictly ordered.
    #[error("type graph is not ordered at entry {index}")]
    TypeGraphOrder {
        /// First out-of-order entry.
        index: usize,
    },
    /// A type traversal received an inconsistent next count.
    #[error("type traversal count {current} cannot advance to {returned}")]
    TypeCountMismatch {
        /// Existing count.
        current: usize,
        /// Count returned by the admission owner.
        returned: usize,
    },
    /// The integer source did not carry canonical bytes.
    #[error("integer source is not canonical")]
    IntegerEncoding(#[source] precision_types::IntegerValueParseError),
}
