//! Names the descriptor model looks for in a contract.

/// File that declares the registry options.
pub(super) const REGISTRY_FILE: &str = "precision/registry/v1/registry.proto";

/// Full name of the extension that carries the registry metadata of a method.
pub(super) const OPERATION_EXTENSION: &str = "precision.registry.v1.operation";

/// Full name of the extension that carries the version of the contract.
pub(super) const CONTRACT_VERSION_EXTENSION: &str = "precision.registry.v1.contract_version";

/// Full name of the field option that declares who wrote what a text field holds.
pub(super) const TEXT_ORIGIN_EXTENSION: &str = "precision.registry.v1.text_origin";

/// Full name of the message option that declares a message the error detail of a refusal carries.
pub(super) const REFUSAL_DETAIL_EXTENSION: &str = "precision.registry.v1.refusal_detail";

/// Full name of the enum of text origins.
pub(super) const TEXT_ORIGIN_ENUM: &str = "precision.registry.v1.TextOrigin";

/// Full name of the enum of effect classes.
pub(super) const EFFECT_CLASS_ENUM: &str = "precision.registry.v1.EffectClass";

/// Full name of the enum of MCP exposures.
pub(super) const MCP_EXPOSURE_ENUM: &str = "precision.registry.v1.McpExposure";

/// Name of the field of the registry options that holds the effect class.
pub(super) const EFFECT_FIELD: &str = "effect";

/// Name of the field of the registry options that holds the command line name.
pub(super) const CLI_NAME_FIELD: &str = "cli_name";

/// Name of the field of the registry options that holds the MCP exposure.
pub(super) const MCP_FIELD: &str = "mcp";

/// Name of the field of the registry options that holds the long-running flag.
pub(super) const LONG_RUNNING_FIELD: &str = "long_running";

/// Independent optional request offer for the complete response-body byte capacity.
pub(super) const RESPONSE_BUDGET_FIELD: &str = "max_response_bytes";

/// Field number of `message_type` in `FileDescriptorProto`.
pub(super) const FILE_MESSAGE_TYPE: i32 = 4;

/// Field number of `enum_type` in `FileDescriptorProto`.
pub(super) const FILE_ENUM_TYPE: i32 = 5;

/// Field number of `service` in `FileDescriptorProto`.
pub(super) const FILE_SERVICE: i32 = 6;

/// Field number of `field` in `DescriptorProto`.
pub(super) const MESSAGE_FIELD: i32 = 2;

/// Field number of `nested_type` in `DescriptorProto`.
pub(super) const MESSAGE_NESTED_TYPE: i32 = 3;

/// Field number of `enum_type` in `DescriptorProto`.
pub(super) const MESSAGE_ENUM_TYPE: i32 = 4;

/// Field number of `value` in `EnumDescriptorProto`.
pub(super) const ENUM_VALUE: i32 = 2;

/// Field number of `method` in `ServiceDescriptorProto`.
pub(super) const SERVICE_METHOD: i32 = 2;
