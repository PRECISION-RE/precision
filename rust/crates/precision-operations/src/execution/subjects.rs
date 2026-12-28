use precision_claims::Element;
use precision_store::Store;
use precision_version_control::VersionControl;

use super::Operations;
use crate::OperationError;

impl<S: Store, V: VersionControl> Operations<S, V> {
    pub(super) fn validate_subject(&self, element: Element) -> Result<(), OperationError> {
        if let Some(input) = element.input()
            && !self.project.manifest()?.inputs().contains(&input)
        {
            return Err(OperationError::InputNotAnalysed { input });
        }
        Ok(())
    }

    pub(super) fn require_address(element: Element) -> Result<(), OperationError> {
        element
            .address()
            .ok_or(OperationError::AddressRequired { element })?;
        Ok(())
    }
}
