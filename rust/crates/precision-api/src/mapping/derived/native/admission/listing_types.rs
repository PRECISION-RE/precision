use super::NativeProjectionAdmission;
use precision_contract::precision::{abi::v1 as abi, types::v1 as wire};
use precision_operations::OperationError;
use precision_pass_host::PassBudget;

impl NativeProjectionAdmission {
    pub(super) fn type_identity(
        value: precision_types::TypeId,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::TypeRef>(budget)?;
        Self::display(value, budget)
    }

    pub(super) fn prototype(
        value: &precision_claims::PrototypeAssertion,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        use precision_claims::PrototypeAssertion;
        Self::storage::<wire::PrototypeAssertion>(budget)?;
        match value {
            PrototypeAssertion::Type { type_id } => Self::type_identity(*type_id, budget)?,
            PrototypeAssertion::ParameterType { type_id, .. }
            | PrototypeAssertion::ReturnType { type_id, .. } => {
                Self::storage::<wire::IndexedType>(budget)?;
                Self::type_identity(*type_id, budget)?;
            }
            PrototypeAssertion::ParameterCount { .. }
            | PrototypeAssertion::ParameterList { .. } => {}
        }
        Ok(())
    }

    pub(super) fn data_type(
        value: &precision_claims::DataTypeAssertion,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        use precision_claims::DataTypeAssertion;
        Self::storage::<wire::DataTypeAssertion>(budget)?;
        match value {
            DataTypeAssertion::Type { type_id } => Self::type_identity(*type_id, budget)?,
            DataTypeAssertion::Shape { shape } => Self::shape(*shape, budget)?,
            DataTypeAssertion::Size { .. } | DataTypeAssertion::MinimumSize { .. } => {}
            DataTypeAssertion::FieldPresence { .. } => {
                Self::storage::<wire::FieldPresenceValue>(budget)?;
            }
            DataTypeAssertion::FieldName { name, .. } => {
                Self::storage::<wire::FieldNameValue>(budget)?;
                Self::text(name.as_str(), budget)?;
            }
            DataTypeAssertion::FieldType { type_id, .. } => {
                Self::storage::<wire::FieldTypeValue>(budget)?;
                Self::type_identity(*type_id, budget)?;
            }
            DataTypeAssertion::FieldOffset { .. }
            | DataTypeAssertion::FieldSize { .. }
            | DataTypeAssertion::FieldMinimumSize { .. } => {
                Self::storage::<wire::FieldBits>(budget)?;
            }
            DataTypeAssertion::Prototype { assertion } => Self::prototype(assertion, budget)?,
            DataTypeAssertion::ObservedInteger { value } => Self::integer(value, budget)?,
            DataTypeAssertion::FieldObservedInteger { value, .. } => {
                Self::storage::<wire::FieldIntegerObservation>(budget)?;
                Self::integer(value, budget)?;
            }
        }
        Ok(())
    }

    fn integer(
        value: &precision_types::IntegerValue,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<wire::IntegerValue>(budget)?;
        budget
            .charge_storage::<u8>(usize::try_from(value.signed_bytes_len()).unwrap_or(usize::MAX))
            .map_err(Self::stopped)
    }

    fn shape(
        value: precision_types::TypeShape,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        use precision_types::TypeShape;
        Self::storage::<wire::TypeShape>(budget)?;
        match value {
            TypeShape::Primitive { .. } | TypeShape::Record { .. } => {}
            TypeShape::Pointer { target } | TypeShape::Alias { target } => {
                Self::type_identity(target, budget)?;
            }
            TypeShape::MemberPointer {
                containing_type,
                target,
            } => {
                Self::storage::<wire::MemberPointerShape>(budget)?;
                Self::type_identity(containing_type, budget)?;
                Self::type_identity(target, budget)?;
            }
            TypeShape::Reference { target, .. } => {
                Self::storage::<wire::ReferenceShape>(budget)?;
                Self::type_identity(target, budget)?;
            }
            TypeShape::Array { element, extent } => {
                Self::storage::<wire::ArrayShape>(budget)?;
                Self::type_identity(element, budget)?;
                if matches!(extent, precision_types::ArrayExtent::Unknown {}) {
                    Self::storage::<wire::UnknownExtent>(budget)?;
                }
            }
            TypeShape::Enumeration { underlying } => {
                Self::storage::<wire::EnumerationShape>(budget)?;
                if let Some(underlying) = underlying {
                    Self::type_identity(underlying, budget)?;
                }
            }
            TypeShape::Qualified { target, .. } => {
                Self::storage::<wire::QualifiedShape>(budget)?;
                Self::type_identity(target, budget)?;
            }
            TypeShape::Function {} => Self::storage::<wire::FunctionShape>(budget)?,
        }
        Ok(())
    }

    pub(super) fn convention(
        value: &precision_claims::ConventionAssertion,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        use precision_claims::ConventionAssertion;
        Self::storage::<abi::ConventionAssertion>(budget)?;
        match value {
            ConventionAssertion::Label { name } => Self::text(name.as_str(), budget)?,
            ConventionAssertion::StackCleanup { .. } => {}
            ConventionAssertion::ParameterLocation { storage, .. } => {
                Self::storage::<abi::ParameterStorage>(budget)?;
                Self::value_storage(storage, budget)?;
            }
            ConventionAssertion::ReturnLocation { storage, .. } => {
                Self::storage::<abi::ReturnStorage>(budget)?;
                Self::value_storage(storage, budget)?;
            }
        }
        Ok(())
    }

    fn value_storage(
        value: &precision_abi::ValueStorage,
        budget: &mut PassBudget<'_>,
    ) -> Result<(), OperationError> {
        Self::storage::<abi::ValueStorage>(budget)?;
        for piece in value.pieces() {
            Self::storage::<abi::StoragePiece>(budget)?;
            match piece.location() {
                precision_abi::StorageLocation::Register { .. } => {
                    Self::storage::<abi::RegisterSlice>(budget)?;
                    Self::storage::<abi::X86Register>(budget)?;
                }
                precision_abi::StorageLocation::Stack { .. } => {
                    Self::storage::<abi::StackLocation>(budget)?;
                }
            }
        }
        Ok(())
    }
}
