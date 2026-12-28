use buffa_descriptor::OneofDescriptor;

use super::constants::ONEOF_RULES_EXTENSION;
use crate::descriptor::{DescriptorError, DescriptorModel, OptionReader};

impl DescriptorModel {
    /// Whether a genuine oneof requires a selected alternative when its message is present.
    ///
    /// Synthetic optional-field oneofs never require selection.
    /// `element` identifies the oneof in a descriptor failure.
    ///
    /// # Errors
    ///
    /// [`DescriptorError`] when the selection option cannot be decoded or has an incompatible type.
    pub fn oneof_required(
        &self,
        oneof: &OneofDescriptor,
        element: &str,
    ) -> Result<bool, DescriptorError> {
        if oneof.is_synthetic() {
            return Ok(false);
        }
        let Some(options) = oneof.options() else {
            return Ok(false);
        };
        let Some(rules) =
            OptionReader::extension_of(self.pool(), options, ONEOF_RULES_EXTENSION, element)?
        else {
            return Ok(false);
        };
        OptionReader::new(&rules).flag("required")
    }
}
