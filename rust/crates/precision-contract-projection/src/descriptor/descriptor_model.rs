use std::sync::Arc;

use buffa::editions::FieldPresence;
use buffa_descriptor::{
    DescriptorPool, FieldDescriptor, FieldKind, MessageDescriptor, MethodDescriptor, ScalarType,
    ServiceDescriptor, SingularKind,
};

use super::constants::{
    CLI_NAME_FIELD, CONTRACT_VERSION_EXTENSION, EFFECT_CLASS_ENUM, EFFECT_FIELD,
    LONG_RUNNING_FIELD, MCP_EXPOSURE_ENUM, MCP_FIELD, OPERATION_EXTENSION,
    REFUSAL_DETAIL_EXTENSION, REGISTRY_FILE, RESPONSE_BUDGET_FIELD, TEXT_ORIGIN_ENUM,
    TEXT_ORIGIN_EXTENSION,
};
use super::documentation::DocumentationIndex;
use super::effect_class::EffectClass;
use super::error::DescriptorError;
use super::idempotency::Idempotency;
use super::mcp_exposure::McpExposure;
use super::operation::Operation;
use super::operation_options::OperationOptions;
use super::option_reader::OptionReader;
use super::response_budget::ResponseBudgetField;
use super::text_origin::TextOrigin;

/// A contract as its descriptor set describes it: the pool of linked descriptors and the comments written before
/// its elements.
///
/// Every projection reads the contract through this model, so the contract has one reader.
#[derive(Debug, Clone)]
pub struct DescriptorModel {
    pool: Arc<DescriptorPool>,
    documentation: DocumentationIndex,
}

impl DescriptorModel {
    /// The model of the descriptor set `bytes`, the wire form of a `FileDescriptorSet`.
    ///
    /// # Errors
    ///
    /// [`DescriptorError::Pool`] when the bytes are not a descriptor set the pool accepts.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DescriptorError> {
        let pool = DescriptorPool::decode(bytes)?;
        let documentation = DocumentationIndex::build(pool.files());
        Ok(Self {
            pool: Arc::new(pool),
            documentation,
        })
    }

    /// The pool of linked descriptors.
    #[must_use]
    pub const fn pool(&self) -> &Arc<DescriptorPool> {
        &self.pool
    }

    /// Whether an operation pages its response: its request has `page_size` and `page_token` and its response has
    /// `next_page_token`, the AIP-158 fields.
    #[must_use]
    pub fn is_paged(&self, operation: &Operation) -> bool {
        let has = |message: &MessageDescriptor, field: &str| {
            message
                .fields()
                .iter()
                .any(|candidate| candidate.name() == field)
        };
        self.message(operation.input())
            .is_some_and(|request| has(request, "page_size") && has(request, "page_token"))
            && self
                .message(operation.output())
                .is_some_and(|response| has(response, "next_page_token"))
    }

    /// An independent optional `uint64 max_response_bytes` request field, regardless of pagination.
    #[must_use]
    pub fn response_budget_field(&self, operation: &Operation) -> Option<ResponseBudgetField> {
        let request = self.message(operation.input())?;
        let field = request.fields().iter().find(|field| {
            field.name() == RESPONSE_BUDGET_FIELD
                && field.kind() == FieldKind::Singular(SingularKind::Scalar(ScalarType::Uint64))
                && field.presence() == FieldPresence::Explicit
                && field.oneof_index().is_none_or(|index| {
                    request
                        .oneofs()
                        .get(usize::from(index))
                        .is_some_and(buffa_descriptor::OneofDescriptor::is_synthetic)
                })
        })?;
        ResponseBudgetField::of(Arc::clone(&self.pool), operation.input(), field)
    }

    /// Who wrote what `field` holds, `None` when the field declares no origin.
    ///
    /// `element` names the field in a failure.
    ///
    /// # Errors
    ///
    /// [`DescriptorError`] when the options of the field cannot be read or hold a value the model does not know.
    pub fn text_origin(
        &self,
        field: &FieldDescriptor,
        element: &str,
    ) -> Result<Option<TextOrigin>, DescriptorError> {
        let Some(options) = field.options() else {
            return Ok(None);
        };
        let Some(number) =
            OptionReader::enum_extension_of(&self.pool, options, TEXT_ORIGIN_EXTENSION, element)?
        else {
            return Ok(None);
        };
        let name = self
            .pool
            .enum_index(TEXT_ORIGIN_ENUM)
            .and_then(|index| self.pool.enumeration(index).value(number))
            .ok_or_else(|| DescriptorError::UnknownEnumNumber {
                enum_name: TEXT_ORIGIN_ENUM.to_owned(),
                number,
            })?
            .name();
        TextOrigin::from_value_name(name).map(Some).ok_or_else(|| {
            DescriptorError::UnknownEnumValue {
                enum_name: TEXT_ORIGIN_ENUM.to_owned(),
                value: name.to_owned(),
            }
        })
    }

    /// Whether `message` declares that the error detail of a refusal carries it.
    ///
    /// # Errors
    ///
    /// [`DescriptorError`] when the options of the message cannot be read.
    pub fn is_refusal_detail(&self, message: &MessageDescriptor) -> Result<bool, DescriptorError> {
        message.options().map_or(Ok(false), |options| {
            OptionReader::bool_extension_of(
                &self.pool,
                options,
                REFUSAL_DETAIL_EXTENSION,
                message.full_name(),
            )
        })
    }

    /// The message named `full_name`, without a leading dot.
    #[must_use]
    pub fn message(&self, full_name: &str) -> Option<&MessageDescriptor> {
        self.pool.message_by_name(full_name)
    }

    /// The comment written before the element `symbol`: a message, a field, an enum, an enum value, a service or
    /// a method, named in full. `None` when the element has none or the set carries no source information.
    #[must_use]
    pub fn documentation(&self, symbol: &str) -> Option<&str> {
        self.documentation.get(symbol)
    }

    /// The version of the contract, `None` when the registry file does not declare one.
    ///
    /// # Errors
    ///
    /// [`DescriptorError::ContractVersion`] when the declared text is not a semantic version.
    pub fn contract_version(&self) -> Result<Option<semver::Version>, DescriptorError> {
        let Some(file) = self.pool.file_by_name(REGISTRY_FILE) else {
            return Ok(None);
        };
        let Some(options) = file.options.as_option() else {
            return Ok(None);
        };
        let Some(extension) = self.pool.extension_by_name(CONTRACT_VERSION_EXTENSION) else {
            return Ok(None);
        };
        let dynamic = buffa_descriptor::reflect::DynamicMessage::from_options(
            Arc::clone(&self.pool),
            options,
        )
        .ok_or_else(|| DescriptorError::OptionsUndecodable {
            element: REGISTRY_FILE.to_owned(),
        })?;
        match dynamic.field_by_number(extension.field().number()) {
            Some(buffa_descriptor::reflect::Value::String(text)) => {
                text.parse()
                    .map(Some)
                    .map_err(|source| DescriptorError::ContractVersion {
                        text: text.clone(),
                        source,
                    })
            }
            _ => Ok(None),
        }
    }

    /// Every method of every service of the set, with the registry metadata it declares.
    ///
    /// # Errors
    ///
    /// [`DescriptorError`] when the registry options of a method cannot be read.
    pub fn operations(&self) -> Result<Vec<Operation>, DescriptorError> {
        let mut operations = Vec::new();
        for service in self.pool.services() {
            for method in service.methods() {
                operations.push(self.operation(service, method)?);
            }
        }
        Ok(operations)
    }

    fn operation(
        &self,
        service: &ServiceDescriptor,
        method: &MethodDescriptor,
    ) -> Result<Operation, DescriptorError> {
        let input = self.pool.message(method.input()).full_name().to_owned();
        let output = self.pool.message(method.output()).full_name().to_owned();
        let idempotency = Idempotency::of(
            method
                .options()
                .and_then(|options| options.idempotency_level),
        );
        Ok(Operation::builder()
            .service(service.full_name().to_owned())
            .method(method.name().to_owned())
            .input(input)
            .output(output)
            .client_streaming(method.is_client_streaming())
            .server_streaming(method.is_server_streaming())
            .idempotency(idempotency)
            .maybe_options(self.operation_options(service, method)?)
            .build())
    }

    fn operation_options(
        &self,
        service: &ServiceDescriptor,
        method: &MethodDescriptor,
    ) -> Result<Option<OperationOptions>, DescriptorError> {
        let Some(options) = method.options() else {
            return Ok(None);
        };
        let element = format!("{}.{}", service.full_name(), method.name());
        let Some(message) =
            OptionReader::extension_of(&self.pool, options, OPERATION_EXTENSION, &element)?
        else {
            return Ok(None);
        };
        let reader = OptionReader::new(&message);
        let effect_value = reader.enum_value_name(EFFECT_FIELD)?;
        let effect = EffectClass::from_value_name(&effect_value).ok_or(
            DescriptorError::UnknownEnumValue {
                enum_name: EFFECT_CLASS_ENUM.to_owned(),
                value: effect_value,
            },
        )?;
        let mcp_value = reader.enum_value_name(MCP_FIELD)?;
        let mcp =
            McpExposure::from_value_name(&mcp_value).ok_or(DescriptorError::UnknownEnumValue {
                enum_name: MCP_EXPOSURE_ENUM.to_owned(),
                value: mcp_value,
            })?;
        Ok(Some(
            OperationOptions::builder()
                .effect(effect)
                .cli_name(reader.text(CLI_NAME_FIELD)?)
                .mcp(mcp)
                .long_running(reader.flag(LONG_RUNNING_FIELD)?)
                .build(),
        ))
    }
}
