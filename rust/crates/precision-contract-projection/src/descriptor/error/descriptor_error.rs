use buffa_descriptor::{FieldKind, PoolError};
use thiserror::Error;

use super::super::option_value_kind::OptionValueKind;

/// Why the descriptor model could not read part of a contract.
#[derive(Debug, Error)]
pub enum DescriptorError {
    /// The bytes are not a descriptor set the pool accepts.
    #[error("the descriptor set is not valid: {0}")]
    Pool(#[from] PoolError),
    /// An imported file is absent from the descriptor set.
    #[error("the imported file {dependency} of {importer} is absent from the descriptor set")]
    MissingImportedFile {
        /// File declaring the import.
        importer: String,
        /// Imported file absent from the pool.
        dependency: String,
    },
    /// The options of an element could not be decoded against the descriptors of the set.
    #[error("the options of {element} could not be decoded")]
    OptionsUndecodable {
        /// Full name of the element.
        element: String,
    },
    /// An enum field of the registry options holds a number the enum does not define.
    #[error("{enum_name} has no value numbered {number}")]
    UnknownEnumNumber {
        /// Full name of the enum.
        enum_name: String,
        /// The number found.
        number: i32,
    },
    /// An enum field of the registry options holds a value this model does not know.
    #[error("{enum_name} holds the value {value}, which the descriptor model does not know")]
    UnknownEnumValue {
        /// Full name of the enum.
        enum_name: String,
        /// Name of the value.
        value: String,
    },
    /// A required option field has no descriptor.
    #[error("the descriptor of field {field} is absent from {message}")]
    MissingField {
        /// Full name of the message.
        message: String,
        /// Name of the field.
        field: String,
    },
    /// A reflected option has an incompatible runtime kind.
    #[error("field {field} of {message} has value kind {actual:?}, expected {expected:?}")]
    UnexpectedValueKind {
        /// Full message name.
        message: String,
        /// Field name.
        field: String,
        /// Required runtime kind.
        expected: OptionValueKind,
        /// Observed runtime kind.
        actual: OptionValueKind,
    },
    /// An option requested as an enum has a different descriptor kind.
    #[error("field {field} of {message} has descriptor kind {actual:?}, expected a singular enum")]
    NonEnumField {
        /// Full message name.
        message: String,
        /// Field name.
        field: String,
        /// Observed descriptor kind.
        actual: FieldKind,
    },
    /// The contract version is not a semantic version.
    #[error("the contract version {text:?} is not a semantic version: {source}")]
    ContractVersion {
        /// The text found.
        text: String,
        /// Why it is refused.
        source: semver::Error,
    },
}
