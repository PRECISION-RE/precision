/// Audited declaration predicates over normalized field projections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldOmission {
    /// `Option::is_none`.
    AbsentOption,
    /// `Vec::is_empty`.
    EmptySequence,
}
