use precision_contract_projection::{DescriptorError, GuardrailReport};
use thiserror::Error;

/// Why the registry could not be built from a descriptor set.
#[derive(Debug, Error)]
pub enum RegistryError {
    /// The descriptor set cannot be read.
    #[error("{0}")]
    Descriptor(#[from] DescriptorError),
    /// The contract breaks a guardrail, so its operations cannot be trusted to be complete.
    #[error("the contract breaks its guardrails:\n{0}")]
    Guardrails(GuardrailReport),
    /// A method carries no registry options although the guardrails passed.
    #[error("the method {method} carries no registry options")]
    MissingOptions {
        /// Full name of the method.
        method: String,
    },
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use precision_contract_projection::DescriptorError;

    use super::RegistryError;
    use crate::OperationRegistry;

    #[test]
    fn malformed_descriptor_admission_retains_the_immediate_and_pool_causes() {
        let failure = OperationRegistry::from_descriptor_set(&[0xff]).unwrap_err();
        let descriptor = failure
            .source()
            .unwrap()
            .downcast_ref::<DescriptorError>()
            .unwrap();
        let DescriptorError::Pool(pool) = descriptor else {
            panic!("invalid descriptor bytes must retain the pool refusal")
        };
        assert!(std::ptr::eq(
            descriptor.source().unwrap().downcast_ref().unwrap(),
            pool
        ));
    }

    #[test]
    fn unknown_enum_numbers_remain_inspectable_leaf_causes() {
        let descriptor = DescriptorError::UnknownEnumNumber {
            enum_name: "fixture.Mode".to_owned(),
            number: 91,
        };
        let diagnostic = descriptor.to_string();
        let registry = RegistryError::from(descriptor);
        assert_eq!(registry.to_string(), diagnostic);
        let descriptor = registry
            .source()
            .unwrap()
            .downcast_ref::<DescriptorError>()
            .unwrap();
        assert!(matches!(
            descriptor, DescriptorError::UnknownEnumNumber { enum_name, number: 91 }
                if enum_name == "fixture.Mode"
        ));
        assert!(descriptor.source().is_none());
    }
}
