use super::ConventionAssertionBorrowed;

/// Semantic variant order of calling convention assertions.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ConventionAssertionKind {
    Label,
    ParameterLocation,
    ReturnLocation,
    StackCleanup,
}

impl From<ConventionAssertionBorrowed<'_>> for ConventionAssertionKind {
    fn from(assertion: ConventionAssertionBorrowed<'_>) -> Self {
        match assertion {
            ConventionAssertionBorrowed::Label { .. } => Self::Label,
            ConventionAssertionBorrowed::ParameterLocation { .. } => Self::ParameterLocation,
            ConventionAssertionBorrowed::ReturnLocation { .. } => Self::ReturnLocation,
            ConventionAssertionBorrowed::StackCleanup { .. } => Self::StackCleanup,
        }
    }
}
