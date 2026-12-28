use precision_abi::{ParameterIndex, ReturnIndex};

use crate::FactComponent;

/// Fixed arbitration slot of a convention assertion.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ConventionAssertionScope {
    Label,
    ParameterLocation(ParameterIndex),
    ReturnLocation(ReturnIndex),
    StackCleanup,
}

impl ConventionAssertionScope {
    /// Independent parameter, output or cleanup property.
    pub(crate) const fn fact_component(self) -> Option<FactComponent> {
        match self {
            Self::Label => None,
            Self::ParameterLocation(index) => Some(FactComponent::Parameter { index }),
            Self::ReturnLocation(index) => Some(FactComponent::Return { index }),
            Self::StackCleanup => Some(FactComponent::StackCleanup {}),
        }
    }
}
